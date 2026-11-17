"""pgo_collect.py - the PGO profile of the player build: run the INSTRUMENTED client + server through bench scenes on this PC, merge on the VM.

    python -I tools/scripts/cross_build.py --pgo-gen --out D:/mc-offload/pgo/exe      # the instrumented mc-client.exe + mc_serve.exe (VM build)
    python -I tools/scripts/pgo_collect.py run   --exe-dir D:/mc-offload/pgo/exe [--scenes gate,farm,gen] [--raw D:/mc-offload/pgo/raw]
    python -I tools/scripts/pgo_collect.py merge [--raw D:/mc-offload/pgo/raw] [--commit SHA]     # -> vendor-private/pgo/mc.profdata (never in git)
    python -I tools/scripts/cross_build.py                                                       # the dist build picks the profile up
    python -I tools/scripts/pgo_collect.py gen-ab --exe-dir A --exe-dir B [--rounds 3]   # server process CPU s generating the gen scene's chunks, A/B
    python -I tools/scripts/pgo_collect.py server-ab --exe-dir A --exe-dir B [--rounds 3] [--spot inside]         # tick-thread ms of mc_serve.exe + client main-thread ms on the farm scene, A/B

`run` sets LLVM_PROFILE_FILE (`<raw>/%m.profraw`: one merged file a binary) and drives, focus-less (bgproc / MC_NO_FOCUS), these scenes:
  gate   the GPU gate rig (gpu_gate.py) at render distance 16 and 32 on the bench world: single player (integrated server), look-round camera
  farm   a creative flat world (dedicated mc_serve.exe) with 60 mobs, 6 minecarts, chests, hoppers, item frames: the entity / block-entity renderers, the server tick
  gen    a fresh world (dedicated server, seed 9001, monsters on): the player hops 200 blocks eight times, so the server generates, populates and sends chunks and the
         client ingests, lights and meshes them
The programs must exit normally for the profile to be written: the client by its `quit` step / bench end, the server by `stop` on its console.
Nothing is covered that no scene does (the Nether / End, GUI screens): the PGO build treats code that never ran as cold. `merge` copies the .profraw files
to the VM and runs the rustc toolchain's llvm-profdata (the same LLVM as the compiler: a profdata of another version is rejected).
"""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import cross_build  # noqa: E402
from farm_repro_sum import rows_of, window  # noqa: E402
import worktree  # noqa: E402

ROOT = worktree.ROOT
RAW = Path("D:/mc-offload/pgo/raw")
PORT = 25611


def log(*a):
    print("[pgo]", *a, flush=True)


def profile_env(raw, extra=None):
    env = bgproc.background_env()
    raw.mkdir(parents=True, exist_ok=True)
    env["LLVM_PROFILE_FILE"] = str(raw / "%m.profraw")
    env.update(extra or {})
    return env


# ---------------------------------------------------------------- scenes
def scene_gate(a, raw):
    exe = Path(a.exe_dir) / "mc-client.exe"
    cmd = [sys.executable, "-I", str(HERE / "gpu_gate.py"), "run", "--run", f"pgo@{exe}@", "--views", a.gate_views, "--rounds", "1", "--warm", "500", "--spin", "400", "--size", "1280x720"]
    log("gate:", " ".join(cmd[3:]))
    subprocess.run(cmd, env=profile_env(raw), check=False)


def server_props(rd, seed, flat, monsters):
    return (f"level-name=world\nlevel-seed={seed}\n{'level-type=FLAT' + chr(10) if flat else ''}server-port={PORT}\nserver-ip=127.0.0.1\nonline-mode=false\nview-distance={rd}\n"
            f"difficulty=1\ngamemode=1\nallow-flight=true\nspawn-animals={str(monsters).lower()}\nspawn-monsters={str(monsters).lower()}\nspawn-npcs=false\n"
            f"generate-structures={str(not flat).lower()}\nwhite-list=false\nmax-players=4\nplayer-idle-timeout=0\n")


def start_server(exe_dir, files, env):
    srv_log = open(files.parent / (files.name + ".server.log"), "w", encoding="utf-8")
    p = bgproc.popen_game([str(Path(exe_dir) / "mc_serve.exe"), "--host", "127.0.0.1", "--port", str(PORT), "--world", str(files / "world"), "--files", str(files),
                          "--jar", str(cross_build.ROOT / "vendor-private" / "1.6.4" / "client.jar")],
                         cwd=str(files), env=env, stdout=srv_log, stderr=subprocess.STDOUT, stdin=subprocess.PIPE, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    p._log = srv_log  # noqa: SLF001
    time.sleep(8)
    return p


def proc_cpu_seconds(pid):
    """Kernel + user CPU seconds of a running process (Windows GetProcessTimes), or None."""
    try:
        import ctypes
        from ctypes import wintypes

        k = ctypes.windll.kernel32
        k.OpenProcess.restype = wintypes.HANDLE
        h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            return None
        t = [wintypes.FILETIME() for _ in range(4)]
        ok = k.GetProcessTimes(h, *[ctypes.byref(x) for x in t])
        k.CloseHandle(h)
        if not ok:
            return None
        f = lambda x: ((x.dwHighDateTime << 32) | x.dwLowDateTime) / 1e7  # noqa: E731
        return f(t[2]) + f(t[3])
    except Exception:  # noqa: BLE001
        return None


def stop_server(p):
    """`stop` on the console: the server saves and exits normally (the profile is written at exit); a kill is the fallback."""
    try:
        p.stdin.write(b"stop\n")
        p.stdin.flush()
        p.wait(timeout=90)
    except Exception:  # noqa: BLE001
        p.kill()
        p.wait()
    p._log.close()  # noqa: SLF001


def gen_steps():
    """The `gen` scene's client steps: the player hops 200 blocks eight times, so the server generates, populates and sends chunks."""
    steps = ["wait:100", "say:/time set 14000"]
    for i in range(1, 9):
        steps += [f"say:/tp Bench {i * 200}.5 110 {(-1) ** i * 90}.5", "wait:150"]
    return steps + ["say:/tp Bench 0.5 110 0.5", "wait:100", "quit"]


def final_tick(files):
    """The `[final]` line of the server log: (ticks, mean ms, p95, p99, max) or None."""
    try:
        for ln in reversed((files.parent / (files.name + ".server.log")).read_text(encoding="utf-8", errors="replace").splitlines()):
            if ln.startswith("[final]"):
                w = ln.replace(",", " ").split()
                return int(w[1]), float(w[4]), float(w[7]), float(w[10]), float(w[13])
    except (OSError, ValueError, IndexError):
        pass
    return None


def spot_steps(farm, spot, measure, fill):
    """cull_farm_pc's spots, plus `inside`: the player stands in the room with the mobs, chests and item frames in view (nothing is culled: the CPU-heavy case)."""
    if spot == "inside":
        return "|".join(["wait:60", "say:/tp Bench 200.5 19 17.5", "wait:40", "lookat:200,20,26", f"wait:{fill}", "lookat:200,20,26", f"wait:{measure}", "quit"])
    return farm.spot_steps(spot, measure, fill)


def scene_farm(a, raw, out):
    import cull_farm_pc as farm  # the world and the spots of the farm repro

    farm.PORT = PORT
    env = profile_env(raw, {"MC_TICKSTAT": "5"})
    files = out / "farm-files"
    shutil.rmtree(out, ignore_errors=True)
    files.mkdir(parents=True)
    (files / "server.properties").write_text(server_props(16, 4242, True, False))
    (files / "ops.txt").write_text("Bench\n")
    jar = cross_build.ROOT / "vendor-private" / "1.6.4" / "client.jar"
    os.environ["LLVM_PROFILE_FILE"] = env["LLVM_PROFILE_FILE"]  # (farm.client builds its env from this process's)
    srv = start_server(a.exe_dir, files, env)
    try:
        farm.client(Path(a.exe_dir), jar, out, "setup", farm.setup_steps(), {}, 16)
        for spot in ("inside", "hidden", "hidden_walk", "hidden_turn", "hidden_churn"):
            farm.client(Path(a.exe_dir), jar, out, f"spot-{spot}", spot_steps(farm, spot, 400, 300), {}, 16)
    finally:
        stop_server(srv)
    log("farm server:", final_tick(files))


def scene_gen(a, raw, out):
    import cull_farm_pc as farm

    env = profile_env(raw, {"MC_TICKSTAT": "5"})
    files = out / "gen-files"
    shutil.rmtree(out, ignore_errors=True)
    files.mkdir(parents=True)
    (files / "server.properties").write_text(server_props(12, 9001, False, True))
    (files / "ops.txt").write_text("Bench\n")
    jar = cross_build.ROOT / "vendor-private" / "1.6.4" / "client.jar"
    os.environ["LLVM_PROFILE_FILE"] = env["LLVM_PROFILE_FILE"]
    farm.PORT = PORT
    srv = start_server(a.exe_dir, files, env)
    try:
        farm.client(Path(a.exe_dir), jar, out, "gen", "|".join(gen_steps()), {}, 12)
    finally:
        stop_server(srv)
    log("gen server:", final_tick(files))


def collect(a):
    raw = Path(a.raw)
    if not a.keep:
        shutil.rmtree(raw, ignore_errors=True)
    out = Path(a.work)
    out.mkdir(parents=True, exist_ok=True)
    scenes = [s for s in a.scenes.split(",") if s]
    t0 = time.time()
    for s in scenes:
        t = time.time()
        if s == "gate":
            scene_gate(a, raw)
        elif s == "farm":
            scene_farm(a, raw, out / "farm")
        elif s == "gen":
            scene_gen(a, raw, out / "gen")
        else:
            raise SystemExit(f"unknown scene {s}")
        log(f"{s} done in {time.time() - t:.0f} s; raw files: {[f'{f.name} {f.stat().st_size / 1e6:.1f} MB' for f in sorted(raw.glob('*.profraw'))]}")
    (raw / "scenes.json").write_text(json.dumps({"scenes": scenes, "seconds": round(time.time() - t0)}))
    if not list(raw.glob("*.profraw")):
        raise SystemExit("[pgo] no .profraw written: did the programs exit normally? (is this the --pgo-gen build?)")


# ---------------------------------------------------------------- merge
def merge(a):
    raw = Path(a.raw)
    files = sorted(raw.glob("*.profraw"))
    if not files:
        raise SystemExit(f"[pgo] no .profraw in {raw}")
    vm = a.vm
    d = "mcwt/pgo-raw"
    remote = cross_build.remote
    remote.ssh(vm, f"rm -rf ~/{d} && mkdir -p ~/{d}")
    for f in files:
        remote.scp_to(vm, f, f"{d}/{f.name}")
    # the compiler's own llvm-profdata (rustup component llvm-tools): the profile format follows the LLVM of rustc
    rc, out, err = remote.ssh(vm, f"cd ~/mc-rs && . tools/env.sh >/dev/null 2>&1; rustup component add llvm-tools >/dev/null 2>&1; "
                                  f"P=$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-profdata; $P --version | sed -n 2p; "
                                  f"$P merge -o ~/{d}/mc.profdata ~/{d}/*.profraw && ls -l ~/{d}/mc.profdata", check=False)
    print(out.decode(), err.decode()[-1500:])
    if rc != 0:
        raise SystemExit("[pgo] llvm-profdata merge failed")
    dest = ROOT / "vendor-private" / "pgo"
    dest.mkdir(parents=True, exist_ok=True)
    if not remote.scp_from(vm, f"{d}/mc.profdata", dest / cross_build.PGO_NAME):
        raise SystemExit("[pgo] could not fetch mc.profdata")
    commit = a.commit or remote.git("rev-parse", "HEAD")
    # the compiler that merged it: cross_build.pgo_check compares it with the VM's before every build that uses the profile
    rustc = cross_build.vm_rustc(vm)
    if not cross_build.rustc_key(rustc):
        log("WARNING: could not read `rustc -vV` on the VM; the profile is stored without a rustc record")
    (dest / (cross_build.PGO_NAME + ".json")).write_text(json.dumps({"commit": commit, "rustc": rustc, "recorded": time.strftime("%Y-%m-%d %H:%M:%S"),
                                                                       "raw": {f.name: f.stat().st_size for f in files},
                                                                       "scenes": json.loads((raw / "scenes.json").read_text()) if (raw / "scenes.json").exists() else None}, indent=1) + "\n")
    log(f"profile -> {dest / cross_build.PGO_NAME} ({(dest / cross_build.PGO_NAME).stat().st_size / 1e6:.1f} MB)")


# ---------------------------------------------------------------- server A/B on the farm scene
def server_ab(a):
    """Mean tick-thread ms of mc_serve.exe over a farm run (MC_TICKSTAT `[final]`) and the client's main-thread ms (cpu_total, entities) at a farm spot, the exe dirs interleaved."""
    import cull_farm_pc as farm

    farm.PORT = PORT
    jar = cross_build.ROOT / "vendor-private" / "1.6.4" / "client.jar"
    base = Path(a.work) / "server-ab"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    env0 = bgproc.background_env({**os.environ, "MC_TICKSTAT": "5"})
    env0.pop("LLVM_PROFILE_FILE", None)
    os.environ.pop("LLVM_PROFILE_FILE", None)
    seed = base / "seed-files"  # the world of the setup run, copied for every run
    seed.mkdir()
    (seed / "server.properties").write_text(server_props(16, 4242, True, False))
    (seed / "ops.txt").write_text("Bench\n")
    srv = start_server(a.exe_dir[0], seed, env0)
    try:
        farm.client(Path(a.exe_dir[0]), jar, base, "setup", farm.setup_steps(), {}, 16)
    finally:
        stop_server(srv)
    res = {d: [] for d in a.exe_dir}
    for r in range(a.rounds):
        order = a.exe_dir if r % 2 == 0 else list(reversed(a.exe_dir))
        for d in order:
            files = base / f"run-{r}-{Path(d).name}"
            shutil.copytree(seed, files)
            srv = start_server(d, files, env0)
            try:
                frames = farm.client(Path(d), jar, base / f"c-{r}-{Path(d).name}", a.spot, spot_steps(farm, a.spot, a.measure, 200), {}, 16)
            finally:
                stop_server(srv)
            t = final_tick(files)
            try:
                win = window(rows_of(frames), a.measure)
                cl = {k: statistics.mean(w.get(k, 0.0) for w in win) for k in ("wall", "cpu_total", "entities")}
            except Exception:  # noqa: BLE001
                cl = {}
            log(f"round {r} {d}: server {t} client {cl}")
            if t:
                res[d].append((t, cl))
    for d, rows in res.items():
        if rows:
            m = lambda i: statistics.median(x[0][i] for x in rows)  # noqa: E731
            c = lambda k: statistics.median(x[1].get(k, 0.0) for x in rows)  # noqa: E731
            print(f"{d}: server mean tick {m(1):.3f} ms p95 {m(2):.3f} p99 {m(3):.3f}; client (spot {a.spot}) wall {c('wall'):.3f} cpu_total {c('cpu_total'):.3f} entities {c('entities'):.3f} ms  ({len(rows)} runs)")


def gen_ab(a):
    """CPU seconds of mc_serve.exe (process total: tick thread + chunk workers) generating the `gen` scene's chunks, the exe dirs interleaved; the same seed every run."""
    import cull_farm_pc as farm

    farm.PORT = PORT
    jar = cross_build.ROOT / "vendor-private" / "1.6.4" / "client.jar"
    base = Path(a.work) / "gen-ab"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    env0 = bgproc.background_env({**os.environ, "MC_TICKSTAT": "5"})
    env0.pop("LLVM_PROFILE_FILE", None)
    os.environ.pop("LLVM_PROFILE_FILE", None)
    res = {d: [] for d in a.exe_dir}
    for r in range(a.rounds):
        for d in (a.exe_dir if r % 2 == 0 else list(reversed(a.exe_dir))):
            files = base / f"run-{r}-{Path(d).name}"
            files.mkdir(parents=True)
            (files / "server.properties").write_text(server_props(12, 9001, False, True))
            (files / "ops.txt").write_text("Bench" + chr(10))
            srv = start_server(d, files, env0)
            try:
                farm.client(Path(d), jar, base / f"c-{r}-{Path(d).name}", "gen", "|".join(gen_steps()), {}, 12)
                cpu = proc_cpu_seconds(srv.pid)
            finally:
                stop_server(srv)
            log(f"round {r} {d}: server cpu {cpu} s, ticks {final_tick(files)}")
            if cpu:
                res[d].append(cpu)
    for d, v in res.items():
        if v:
            print(f"{d}: server CPU {statistics.median(v):.2f} s (runs {', '.join(f'{x:.2f}' for x in v)})")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--exe-dir", required=True, help="the --pgo-gen build (mc-client.exe, mc_serve.exe)")
    r.add_argument("--raw", default=str(RAW))
    r.add_argument("--work", default="D:/mc-offload/pgo/work")
    r.add_argument("--scenes", default="gate,farm,gen")
    r.add_argument("--gate-views", default="16,32")
    r.add_argument("--keep", action="store_true", help="keep the .profraw files of an earlier run (they merge)")
    m = sub.add_parser("merge")
    m.add_argument("--raw", default=str(RAW))
    m.add_argument("--vm", default=cross_build.remote.DEFAULT_VM, choices=sorted(cross_build.remote.VMS))
    m.add_argument("--commit", help="the commit the instrumented build was made from (default: HEAD)")
    s = sub.add_parser("server-ab")
    s.add_argument("--exe-dir", action="append", required=True)
    s.add_argument("--rounds", type=int, default=3)
    s.add_argument("--measure", type=int, default=1200)
    s.add_argument("--spot", default="hidden", help="the farm spot of the client (cull_farm_pc.spot_steps)")
    s.add_argument("--work", default="D:/mc-offload/pgo/work")
    g = sub.add_parser("gen-ab")
    g.add_argument("--exe-dir", action="append", required=True)
    g.add_argument("--rounds", type=int, default=3)
    g.add_argument("--work", default="D:/mc-offload/pgo/work")
    a = ap.parse_args()
    {"run": collect, "merge": merge, "server-ab": server_ab, "gen-ab": gen_ab}[a.cmd](a)


if __name__ == "__main__":
    main()
