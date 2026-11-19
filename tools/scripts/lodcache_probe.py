"""LOD keep-cache (S2) A/B rig: how long the far field takes to get detailed when a client reconnects to a server WITHOUT the LOD service (`lod-server-cache=false`;
the client builds its own LOD from the seed the server shares and the chunks it is sent), cold cache against warm cache, and after a sampler version bump.

    python -I tools/scripts/lodcache_probe.py trial TAG --exe DIR [--lod-distance 48] [--rd 8] [--hold 150] [--out DIR]
    python -I tools/scripts/lodcache_probe.py table TAG [TAG ...]

`DIR` holds mc-client.exe and mc_serve.exe (a cross build: `cross_build.py --fast --out DIR`). One trial = one server (fresh world, seed 4242, kept up) and three
client sessions with the SAME game folder (so the same lodcache):
  1. cold     the first connection (empty cache)
  2. again    a reconnect (the old build wipes the client-built cache on every connection; the new one finds it by server + seed)
  3. bump     a reconnect of a build that acts as one with a newer sampler (`MC_LOD_SAMPLER_BUMP=1`, a test hook of `lod_seed.rs`): the old build purges every seed
              section (an empty far field again), the new one keeps drawing them while it regenerates
Each session stands at the same spot for `--hold` seconds and takes a picture 5, 15 and 40 s after joining; MC_LOD_LOG gives the `[lod-ttd]` lines, one a second
(`lod_look_metrics.ttd_from_log`: seconds until nothing is waiting any more, and until nothing in view waits). Output: `--out` (default
U:/mcwt/reports/lod-s2-shots): `<tag>-<session>.log`, `<tag>-<session>-t<s>.png`, `numbers.txt`. Work dir: `MC_LODCACHE_DIR` (default
D:/mc-offload/scratch/agent-a2862b3b3ec1a5e5e). The game runs through bgproc / pc_gate (one PC game session, no focus).
"""
import argparse
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402

WORK = Path(os.environ.get("MC_LODCACHE_DIR", "D:/mc-offload/scratch/agent-a2862b3b3ec1a5e5e"))
PORT = 25779
SHOTS = (5, 15, 40)
SESSIONS = (("cold", 0), ("again", 0), ("bump", 1))


def start_server(exe, files, lod_max, view):
    props = (f"online-mode=false\nserver-ip=127.0.0.1\nserver-port={PORT}\nlevel-name=world\nlevel-seed=4242\nview-distance={view}\n"
             f"max-lod-render-distance={lod_max}\nlod-server-cache=false\n")
    (files / "server.properties").write_text(props)
    (files / "ops.txt").write_text("Bench\n")
    out = open(files / "server.out", "w", encoding="utf-8")
    jar = HERE.parents[1] / "vendor-private" / "1.6.4" / "client.jar"
    p = bgproc.popen_game([str(exe / "mc_serve.exe"), "--world", str(files / "world"), "--files", str(files), "--host", "127.0.0.1", "--port", str(PORT), "--view", str(view),
                           "--op", "Bench", "--jar", str(jar)], cwd=files, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.PIPE)
    return p, out


def stop_server(p, out):
    try:
        p.stdin.write(b"stop\n")
        p.stdin.flush()
        p.wait(timeout=60)
    except Exception:
        p.kill()
        p.wait()
    out.close()


def session(exe, game, out, tag, name, bump, rd, lod_distance, hold, prep=False):
    game.mkdir(parents=True, exist_ok=True)
    (game / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "difficulty": "1", "fpsLimit": "0"}.items()), encoding="utf-8")
    # (the clock of the shots starts when the script does: `wait:100` = the 5 s the join takes; the first shot is 5 s after that)
    steps = ["wait:100", "say:/gamemode 1", "say:/gamerule doDaylightCycle false", "say:/time set 6000", "say:/tp Bench 8.5 200 8.5", "look:270,14", "wait:4"]
    t = 0

    def hover(ticks):
        # (the player hangs over the jungle canopy: a teleport back every 1.5 s keeps it up there; creative does not fly by itself)
        out_steps = []
        while ticks > 0:
            n = min(30, ticks)
            out_steps += ["say:/tp Bench 8.5 200 8.5", f"wait:{n}"]
            ticks -= n
        return out_steps

    if prep:
        # (a throwaway client: the server saves the spot, so every measured session joins where it stands and fills the same ring)
        steps += ["wait:60", "quit"]
    else:
        for s in SHOTS:
            steps += hover((s - t) * 20) + [f"shot:{(out / f'{tag}-{name}-t{s}.png').as_posix()}"]
            t = s
        steps += hover(max(0, hold - t) * 20) + ["quit"]
    sc = game.parent / f"script-{tag}-{name}.txt"
    sc.write_text("|".join(steps))
    jar = HERE.parents[1] / "vendor-private" / "1.6.4" / "client.jar"
    cmd = [str(exe / "mc-client.exe"), "--jar", str(jar), "--gameDir", str(game), "--username", "Bench", "--no-tips", "--width", "1280", "--height", "720", "--do", "@" + str(sc),
           "--connect", f"127.0.0.1:{PORT}"]
    env = dict(os.environ, MC_NO_FOCUS="1", MC_AUTO_RESPAWN="1", MC_SCRIPT_DEAD_OK="1", MC_GFX_RENDERER="vulkan", MC_GFX_RENDER_DISTANCE=str(rd), MC_LOD_LOG="1",
               MC_OPT_LOD="on", MC_OPT_LOD_DISTANCE=str(lod_distance), MC_OPT_LOD_CACHE_MB="2048")
    if bump:
        env["MC_LOD_SAMPLER_BUMP"] = str(bump)
    log = out / f"{tag}-{name}.log"
    lf = open(log, "w", encoding="utf-8")
    t0 = time.time()
    p = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
    try:
        p.wait(timeout=hold + 240)
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()
        lf.close()
    print(f"{tag} {name}: {time.time() - t0:.0f} s", flush=True)
    return log


def trial(a):
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    exe = Path(a.exe)
    files = WORK / f"files-{a.tag}"
    game = WORK / f"game-{a.tag}" / "game"
    for d in (files, game.parent):
        if d.exists():
            shutil.rmtree(d)
    files.mkdir(parents=True)
    p, so = start_server(exe, files, a.lod_distance, a.rd)
    try:
        time.sleep(25)
        session(exe, game.parent / "game-prep", out, a.tag, "prep", 0, a.rd, a.lod_distance, 0, prep=True)
        for name, bump in SESSIONS:
            session(exe, game, out, a.tag, name, bump, a.rd, a.lod_distance, a.hold)
    finally:
        stop_server(p, so)
    table(argparse.Namespace(tags=[a.tag], out=a.out))


def sharp(text, settle=3, hz=20.0):
    """From the `[lod-ttd]` lines (one a second; `age` in ticks): the seconds from the first line to the first line from which nothing waits (waiting 0, queued 0, at
    least 90 % of the final resident count) and the resident count stays put for `settle` lines; and what was resident 5, 15 and 40 s after the first line (share of the
    final count). (`ttd_from_log` counts the empty first lines of a plan that has not listed its sections yet as settled.)"""
    rows = []
    for line in text.splitlines():
        if line.startswith("[lod-ttd] "):
            f = line.split()
            try:
                rows.append({f[i]: int(f[i + 1]) for i in range(1, len(f) - 1, 2)})
            except ValueError:
                pass
    out = {"sharp_s": None, "sharp_view_s": None, "samples": len(rows), "last_waiting": rows[-1]["waiting"] if rows else None, "resident": []}
    if not rows:
        return out
    t0 = rows[0]["age"]
    final = max(1, rows[-1]["resident"])
    for key, field in (("sharp_s", "waiting"), ("sharp_view_s", "view_waiting")):
        for i in range(len(rows) - settle + 1):
            win = rows[i:i + settle]
            if all(r[field] == 0 and r["queued"] == 0 and r["resident"] >= 0.9 * final and r["wanted"] > 0 for r in win) and win[0]["resident"] == win[-1]["resident"]:
                out[key] = (win[0]["age"] - t0) / hz
                break
    for s in SHOTS:
        r = next((r for r in rows if (r["age"] - t0) / hz >= s), None)
        out["resident"].append(f"{s}s:{100 * r['resident'] / final:.0f}%" if r else f"{s}s:-")
    return out


def table(a):
    out = Path(a.out)
    rows = []
    for tag in a.tags:
        for name, _ in SESSIONS:
            log = out / f"{tag}-{name}.log"
            if not log.exists():
                continue
            text = log.read_text(errors="replace")
            r = sharp(text)
            seed = [l for l in text.splitlines() if l.startswith("[lod-seed] filled")]
            rows.append(f"{tag:<10} {name:<6} sharp_s {r['sharp_s']}  sharp_view_s {r['sharp_view_s']}  resident {' '.join(r['resident'])}  last_waiting {r['last_waiting']}  {seed[-1][:110] if seed else ''}")
    txt = "\n".join(rows)
    print(txt)
    with open(out / "numbers.txt", "a", encoding="utf-8") as f:
        f.write(txt + "\n")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("trial")
    s.add_argument("tag")
    s.add_argument("--exe", required=True)
    s.add_argument("--rd", type=int, default=8)
    s.add_argument("--lod-distance", type=int, default=48)
    s.add_argument("--hold", type=int, default=150)
    s.add_argument("--out", default="U:/mcwt/reports/lod-s2-shots")
    s = sub.add_parser("table")
    s.add_argument("tags", nargs="+")
    s.add_argument("--out", default="U:/mcwt/reports/lod-s2-shots")
    a = ap.parse_args()
    {"trial": trial, "table": table}[a.cmd](a)


if __name__ == "__main__":
    main()
