#!/usr/bin/env python3
"""Multi-client readiness run of `mc_serve` (PT1, 2026-10-20): the console admin commands, then a bot soak.

    python -I tools/scripts/soak_serve.py run  --bin DIR --out DIR [--bots 12] [--minutes 25] [--seed 7] [--skip admin|soak]
    python -I tools/scripts/soak_serve.py vm   [--vm aws] [--bots 12] [--minutes 25]     # build + run on the VM, report to U:/mcwt/reports

`run` needs `mc_serve` and `mc_bot` (DIR; `cargo build --release -p mc-server --bins --features mc-server/perf-layer`), everything on
127.0.0.1, own world / files / log dirs under OUT. Every process it starts is killed in `finally`.

admin: the server's console takes op / deop, whitelist (on, add, remove, list, reload, off), ban / pardon / ban-ip / pardon-ip /
banlist, kick, save-all / save-off / save-on, list, say, tell, stop; the files ops.txt, white-list.txt, banned-players.txt and
banned-ips.txt are checked after each change and again after a restart, and bots try to join (not whitelisted, banned, IP-banned,
kicked, ok). soak: `mc_bot --portal --churn` bots (joining, walking, building, fighting, chatting, dying and respawning, nether
portal trips, voluntary quits / abrupt drops / frozen clients) while a thread types admin lines (save-all, kick, ban / pardon, say,
list, op / deop); `MC_TICKSTAT=60` makes the server print its tick times and memory. The verdict greps both logs for panics.
"""
import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXE = ".exe" if os.name == "nt" else ""
BAD = re.compile(r"panicked|Failed to handle packet|not ported|stack overflow|Internal server error", re.I)


class Server:
    """mc_serve with a stdin pipe and its output in a log file."""

    def __init__(self, bindir, work, port, extra=(), env=None, name="server"):
        work.mkdir(parents=True, exist_ok=True)
        self.work, self.port = work, port
        self.log_path = work / f"{name}.log"
        self.log = open(self.log_path, "ab")
        e = dict(os.environ, RUST_BACKTRACE="1", **(env or {}))
        jar = next((p for p in (ROOT / "vendor-private/1.6.4/client.jar", Path.home() / "mc-rs/vendor-private/1.6.4/client.jar") if p.exists()), None)
        args = [str(bindir / f"mc_serve{EXE}"), "--host", "127.0.0.1", "--port", str(port), "--world", str(work / "world"), "--files", str(work)]
        if jar:
            args += ["--jar", str(jar)]
        self.p = bgproc.popen_game(args + list(extra), stdin=subprocess.PIPE, stdout=self.log, stderr=subprocess.STDOUT, cwd=work, env=e)

    def text(self):
        if not self.log.closed:
            self.log.flush()
        return self.log_path.read_text(errors="replace")

    def wait_ready(self, timeout=300):
        t0 = time.time()
        while time.time() - t0 < timeout:
            if "Listening on" in self.text():
                return
            if self.p.poll() is not None:
                raise SystemExit(f"mc_serve ended during start ({self.p.returncode}):\n{self.text()[-2000:]}")
            time.sleep(0.5)
        raise SystemExit("mc_serve did not start in time")

    def cmd(self, line):
        self.p.stdin.write((line + "\n").encode())
        self.p.stdin.flush()

    def say_and_wait(self, line, wait=0.4):
        """Types a console line and returns the log text it added (queued commands run at the end of the next tick)."""
        before = len(self.text())
        self.cmd(line)
        time.sleep(wait)
        return self.text()[before:]

    def stop(self, timeout=90):
        if self.p.poll() is None:
            try:
                self.cmd("stop")
            except OSError:
                pass
            try:
                self.p.wait(timeout)
            except subprocess.TimeoutExpired:
                self.p.kill()
                self.p.wait()
        self.log.close()
        return self.p.returncode

    def kill(self):
        if self.p.poll() is None:
            self.p.kill()
            self.p.wait()
        if not self.log.closed:
            self.log.close()


def bot(bindir, out, port, prefix, bots, minutes, seed=1, extra=(), timeout=None):
    """Runs mc_bot to its end; returns its output."""
    p = bgproc.run_game([str(bindir / f"mc_bot{EXE}"), "--port", str(port), "--prefix", prefix, "--bots", str(bots), "--minutes", str(minutes),
                        "--seed", str(seed), *extra], capture_output=True, text=True, timeout=timeout or minutes * 60 + 120)
    n = len(list(out.glob(f"bot-{prefix}*.log")))
    (out / f"bot-{prefix}{n or ''}.log").write_text(p.stdout + p.stderr)
    return p.stdout


class Report:
    def __init__(self):
        self.lines, self.failed = [], 0

    def check(self, ok, what, detail=""):
        self.lines.append(f"{'ok  ' if ok else 'FAIL'} {what}" + (f"   [{detail}]" if detail and not ok else ""))
        print(self.lines[-1], flush=True)
        if not ok:
            self.failed += 1

    def note(self, text):
        self.lines.append(text)
        print(text, flush=True)


def read_list(path):
    return [l.strip() for l in path.read_text(errors="replace").splitlines() if l.strip()] if path.exists() else []


def admin(bindir, out, rep, port):
    work = out / "admin"
    shutil.rmtree(work, ignore_errors=True)
    s = Server(bindir, work, port, ["--max", "6", "--seed", "11"], name="server-1")
    try:
        s.wait_ready()
        rep.note("== admin: first run")
        c = s.say_and_wait
        rep.check("Opped" in c("op Alice") or "commands.op.success" in s.text(), "op Alice answered")
        c("op Bob")
        c("deop Bob")
        time.sleep(0.5)
        ops = [l.lower() for l in read_list(work / "ops.txt")]
        rep.check(ops == ["alice"], "ops.txt after op Alice, op Bob, deop Bob", str(ops))
        c("whitelist add wl1")
        c("whitelist add gone1")
        c("whitelist remove gone1")
        # vanilla 1.6.4 bug kept: "whitelist add" stores the name as typed, the login check lower-cases it, so "Mixed1" never matches
        # until the file is read again (reload / restart lower-cases every line)
        c("whitelist add Mixed1")
        c("whitelist on")
        time.sleep(0.5)
        wl = [l.lower() for l in read_list(work / "white-list.txt")]
        rep.check(sorted(wl) == ["mixed1", "wl1"], "white-list.txt after add / add / remove", str(wl))
        props = (work / "server.properties").read_text()
        rep.check("white-list=true" in props, "whitelist on written to server.properties")
        out_list = c("whitelist list")
        rep.check("wl1" in out_list.lower() or "commands.whitelist.list" in out_list, "whitelist list answers", out_list[-200:])
        o = bot(bindir, out, port, "Mixed", 1, 0.15)
        rep.check("not white-listed" in o, "vanilla bug kept: a mixed-case name added with whitelist add is refused", o[-300:])
        c("whitelist reload")
        o = bot(bindir, out, port, "Mixed", 1, 0.2, extra=["--no-kill", "--no-fall"])
        rep.check(re.search(r"sessions 1 ", o) is not None, "...and accepted after whitelist reload", o[-300:])
        c("ban Bn1 you are banned for the soak")
        c("ban-ip 10.9.8.7")
        c("pardon Nobody1")
        time.sleep(0.5)
        bans = read_list(work / "banned-players.txt")
        ipb = read_list(work / "banned-ips.txt")
        rep.check(any(l.lower().startswith("bn1|") for l in bans if not l.startswith("#")), "banned-players.txt holds Bn1", str(bans))
        rep.check(any(l.startswith("10.9.8.7|") for l in ipb if not l.startswith("#")), "banned-ips.txt holds 10.9.8.7", str(ipb))
        rep.note("   banned-players.txt: " + " / ".join(bans[-2:]))
        c("banlist")
        c("banlist ips")
        # who gets in: a whitelisted bot yes, others no
        o = bot(bindir, out, port, "Wl", 1, 0.25, extra=["--no-kill", "--no-fall"])
        rep.check(re.search(r"sessions 1 ", o) is not None, "a white-listed player joins", o[-300:])
        o = bot(bindir, out, port, "Nw", 1, 0.15)
        rep.check("not white-listed" in o, "a player who is not white-listed is refused", o[-300:])
        c("whitelist off")
        o = bot(bindir, out, port, "Bn", 1, 0.15)
        rep.check("banned from this server" in o, "a banned name is refused", o[-300:])
        c("pardon Bn1")
        time.sleep(0.3)
        o = bot(bindir, out, port, "Bn", 1, 0.15, extra=["--no-kill", "--no-fall"])
        rep.check(re.search(r"sessions 1 ", o) is not None, "a pardoned name joins", o[-300:])
        c("ban-ip 127.0.0.1")
        o = bot(bindir, out, port, "Ip", 1, 0.15)
        rep.check("IP address is banned" in o, "a banned address is refused", o[-300:])
        c("pardon-ip 127.0.0.1")
        time.sleep(0.3)
        # kick and say / tell / list / save-* while a bot is on
        res = {}
        t = threading.Thread(target=lambda: res.update(o=bot(bindir, out, port, "Kk", 1, 0.5, extra=["--no-kill", "--no-fall"])))
        t.start()
        time.sleep(6)
        rep.check("Kk1" in c("list") or "1/6" in s.text() or "players.online" in s.text(), "list shows the player")
        c("say hello from the console")
        c("tell Kk1 a private word")
        c("save-off")
        c("save-all")
        c("save-on")
        c("kick Kk1 time to go")
        t.join()
        rep.check("kicked: time to go" in res["o"] or "time to go" in res["o"], "kick reaches the player with its reason", res["o"][-300:])
        c("whitelist on")
        c("op Wl1")
        c("save-all")
        time.sleep(2)
        # stop with a player in: it is kicked with "Server closed" (PlayerManager.onServerClosed) and the exit code is 0
        res2 = {}
        t2 = threading.Thread(target=lambda: res2.update(o=bot(bindir, out, port, "Wl", 1, 0.4, extra=["--no-kill", "--no-fall"])))
        t2.start()
        time.sleep(8)
        rc = s.stop()
        t2.join()
        rep.check("Server closed" in res2["o"], "a player who is in at stop is told 'Server closed'", res2["o"][-300:])
        rep.check(rc == 0, "stop exits 0 after saving", f"rc={rc}")
        log = s.text()
        rep.check(not BAD.search(log), "no panic in the first server log", (BAD.search(log) or [""])[0])
        rep.check((work / "world" / "level.dat").exists(), "level.dat saved")
        # second run: the files are read at start
        rep.note("== admin: restart (the lists are read from the files)")
        s2 = Server(bindir, work, port, ["--max", "6"], name="server-2")
        try:
            s2.wait_ready()
            time.sleep(1)
            ops = [l.lower() for l in read_list(work / "ops.txt")]
            rep.check(ops == ["alice", "wl1"], "ops.txt kept over the restart", str(ops))
            o = bot(bindir, out, port, "Zz", 1, 0.15)
            rep.check("not white-listed" in o, "the whitelist (white-list=true) is enforced again after the restart", o[-300:])
            s2.say_and_wait("whitelist add Zz1")
            s2.say_and_wait("whitelist reload")
            o = bot(bindir, out, port, "Zz", 1, 0.25, extra=["--no-kill", "--no-fall"])
            rep.check(re.search(r"sessions 1 ", o) is not None, "a name added to the whitelist joins", o[-300:])
            # a player file that is garbage (a crashed write, a bad copy): the player gets a new one, the server goes on
            s2.say_and_wait("whitelist add cr1")
            (work / "world" / "players").mkdir(parents=True, exist_ok=True)
            (work / "world" / "players" / "Cr1.dat").write_bytes(bytes(range(256)) * 3)
            o = bot(bindir, out, port, "Cr", 1, 0.25, extra=["--no-kill", "--no-fall"])
            rep.check(re.search(r"sessions 1 ", o) is not None, "a player whose .dat file is garbage still joins", o[-300:])
            rep.check(s2.p.poll() is None, "the server survived the garbage player file")
            s2.say_and_wait("ban Zz1")
            o = bot(bindir, out, port, "Zz", 1, 0.15)
            rep.check("banned from this server" in o, "a ban applies without a restart", o[-300:])
            rc = s2.stop()
            rep.check(rc == 0, "second stop exits 0", f"rc={rc}")
            rep.check(not BAD.search(s2.text()), "no panic in the second server log")
        finally:
            s2.kill()
    finally:
        s.kill()


def soak(bindir, out, rep, port, bots, minutes, seed):
    work = out / "soak"
    shutil.rmtree(work, ignore_errors=True)
    rep.note(f"== soak: {bots} bots, {minutes} min, seed {seed}")
    ops = [x for i in range(bots) for x in ("--op", f"Bot{i + 1}")]
    s = Server(bindir, work, port, ["--max", str(bots + 4), "--seed", str(seed), *ops], env={"MC_TICKSTAT": "60"}, name="server")
    stop = threading.Event()
    bad_threads = []
    timers = []

    def later(delay, line):
        t = threading.Timer(delay, lambda: s.cmd(line) if s.p.poll() is None else None)
        t.daemon = True
        timers.append(t)
        t.start()
    try:
        s.wait_ready()
        s.cmd("gamerule doDaylightCycle false")
        s.cmd("time set 13000")

        def admin_noise():
            rng = random.Random(seed)
            t_end = time.time() + minutes * 60
            n = 0
            while not stop.wait(rng.uniform(8, 25)) and time.time() < t_end:
                n += 1
                victim = f"Bot{rng.randrange(bots) + 1}"
                pick = rng.randrange(8)
                try:
                    if pick == 0:
                        s.cmd("save-all")
                    elif pick == 1:
                        s.cmd(f"kick {victim} soak kick")
                    elif pick == 2:
                        s.cmd(f"ban {victim} soak ban")
                        later(rng.uniform(6, 15), f"pardon {victim}")
                    elif pick == 3:
                        s.cmd("say the server says hello")
                    elif pick == 4:
                        s.cmd("list")
                    elif pick == 5:
                        s.cmd(f"deop {victim}")
                        later(rng.uniform(5, 12), f"op {victim}")
                    elif pick == 6:
                        s.cmd(f"tell {victim} hi")
                    else:
                        s.cmd("save-off")
                        later(rng.uniform(3, 9), "save-on")
                except OSError as e:
                    bad_threads.append(str(e))
                    return

        th = threading.Thread(target=admin_noise, daemon=True)
        th.start()
        # one bot process runs all the bots (as docs/SOAK_SERVE.md); a second one with another seed and prefix doubles the churn
        o = bot(bindir, out, port, "Bot", bots, minutes, seed=seed, extra=["--portal", "--churn"])
        stop.set()
        th.join(timeout=5)
        rep.note("   bot summary:")
        for l in o.splitlines():
            if l.startswith("Bot") and "sessions" in l:
                rep.note("   " + l)
        bang = [l for l in o.splitlines() if "!!" in l]
        kinds = {}
        for l in bang:
            k = re.sub(r"\d+", "N", l.split("!!", 1)[1].strip())[:70]
            kinds[k] = kinds.get(k, 0) + 1
        for k, n in sorted(kinds.items(), key=lambda kv: -kv[1])[:12]:
            rep.note(f"   !! {n:4d} x {k}")
        rep.check(s.p.poll() is None, "the server is still running after the bots", f"rc={s.p.poll()}")
        for t in timers:
            t.cancel()
        for i in range(bots):
            s.cmd(f"pardon Bot{i + 1}")
        s.cmd("save-on")
        time.sleep(1)
        log = s.text()
        stats = [l for l in log.splitlines() if l.startswith("[tickstat]")]
        for l in stats[:2] + stats[-3:]:
            rep.note("   " + l)
        rc = s.stop()
        log = s.text()
        final = [l for l in log.splitlines() if l.startswith("[final]")]
        rep.note("   " + (final[-1] if final else "(no final tick line)"))
        rep.check(rc == 0, "stop exits 0", f"rc={rc}")
        slow = [l for l in log.splitlines() if "slow tick" in l]
        saves = sum(1 for l in slow if "tick % 900 = 0" in l)
        rep.note(f"   ticks of 500 ms or more: {len(slow)} ({saves} of them the 900-tick save); 'Can't keep up!' x {log.count('keep up!')}")
        bad = [l for l in log.splitlines() if BAD.search(l)]
        rep.check(not bad, f"no panic / packet failure / overload in the server log ({len(bad)} lines)", "\n".join(bad[:8]))
        kicked_timeout = log.count("Read timed out")
        rep.note(f"   server log: {log.count(chr(10))} lines, 'Read timed out' x {kicked_timeout}, 'lost connection' x {log.count('lost connection')}")
        mem = [int(x) for x in re.findall(r"memory (\d+) kB", log)]
        if mem:
            rep.note(f"   memory kB: first {mem[0]}, max {max(mem)}, last {mem[-1]}")
        # a restart over the soaked world
        s3 = Server(bindir, work, port, ["--max", "6"], name="server-after")
        try:
            s3.wait_ready()
            o = bot(bindir, out, port, "Bot", 2, 0.5, seed=seed + 1, extra=["--no-kill"])
            rep.check(all(f"sessions 1" in l or "sessions 2" in l for l in o.splitlines() if l.startswith("Bot")), "the soaked world loads and takes players again", o[-300:])
            rc = s3.stop()
            rep.check(rc == 0, "stop after the reload exits 0", f"rc={rc}")
            rep.check(not BAD.search(s3.text()), "no panic after the reload")
        finally:
            s3.kill()
    finally:
        stop.set()
        s.kill()


def fuzz(bindir, out, rep, port, seed, minutes):
    """Bots that send packets with random (parsable) bodies: the server must survive; a handler that panics kicks that player only."""
    work = out / "soak"
    rep.note(f"== fuzz: 4 bots, {minutes} min, random packet bodies")
    s = Server(bindir, work, port, ["--max", "10", "--seed", str(seed)], env={"MC_TICKSTAT": "30"}, name="server-fuzz")
    try:
        s.wait_ready()
        o = bot(bindir, out, port, "Fz", 4, minutes, seed=seed + 5, extra=["--fuzz", "--no-kill"])
        for l in o.splitlines():
            if l.startswith("Fz") and "sessions" in l:
                rep.note("   " + l)
        alive = s.p.poll() is None
        rep.check(alive, "the server survived the random packets", f"rc={s.p.poll()}")
        log = s.text()
        contained = log.count("Failed to handle packet")
        rep.note(f"   contained handler panics (the player was kicked, the server went on): {contained}")
        for l in [l for l in log.splitlines() if "Failed to handle packet" in l][:5]:
            rep.note("   " + l[:200])
        panics = sorted(set(re.findall(r"panicked at (.*)", log)))
        for m in panics[:10]:
            rep.note("   panic site: " + m[:160])
        if alive:
            rc = s.stop()
            rep.check(rc == 0, "stop exits 0 after the random packets", f"rc={rc}")
    finally:
        s.kill()


def cmd_run(a):
    bindir, out = Path(a.bin), Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    rep = Report()
    try:
        if a.skip != "admin":
            admin(bindir, out, rep, a.port)
        if a.skip != "soak":
            soak(bindir, out, rep, a.port + 1, a.bots, a.minutes, a.seed)
            fuzz(bindir, out, rep, a.port + 2, a.seed, a.fuzz_minutes)
    finally:
        (out / "summary.txt").write_text("\n".join(rep.lines) + "\n")
    print(f"SOAK {'OK' if not rep.failed else 'FAILED'} ({rep.failed} failed)")
    return 1 if rep.failed else 0


def cmd_vm(a):
    sys.path.insert(0, str(ROOT / "tools" / "scripts"))
    import remote  # noqa: E402

    sha = remote.snapshot_commit()
    remote.sync(a.vm, [sha])
    name = remote.snapname_for_cwd()
    tgt = f"$HOME/mcwt/target-{name}-soak"
    out = f"$HOME/mcwt/soak-{name}"
    body = (f"cargo build --release -p mc-server --bins --features mc-server/perf-layer --target-dir \"{tgt}\" 2>&1 | tail -3\n"
            f"rm -rf \"{out}\"\n"
            f"python3 -I tools/scripts/soak_serve.py run --bin \"{tgt}/release\" --out \"{out}\" --bots {a.bots} --minutes {a.minutes} "
            f"--seed {a.seed} --port {a.port} --skip {a.skip or 'none'} --fuzz-minutes {a.fuzz_minutes}\n")
    job, rc = remote.run(a.vm, "soak", name, sha, body)
    dest = remote.REPORTS / f"soak-{name}-{a.vm}"
    shutil.rmtree(dest, ignore_errors=True)
    dest.mkdir(parents=True, exist_ok=True)
    remote.scp_from(a.vm, f"mcwt/soak-{name}/summary.txt", dest / "summary.txt")
    print(f"[soak] summary in {dest}; the full logs stay on {a.vm}: ~/mcwt/soak-{name}")
    return rc


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("run", "vm"):
        p = sub.add_parser(name)
        p.add_argument("--bots", type=int, default=12)
        p.add_argument("--minutes", type=float, default=25)
        p.add_argument("--seed", type=int, default=7)
        p.add_argument("--port", type=int, default=25590)
        p.add_argument("--fuzz-minutes", type=float, default=2)
        p.add_argument("--skip", choices=["admin", "soak", "none"])
        if name == "run":
            p.add_argument("--bin", required=True)
            p.add_argument("--out", required=True)
        else:
            p.add_argument("--vm", default="oracle")
    a = ap.parse_args(argv)
    return cmd_run(a) if a.cmd == "run" else cmd_vm(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
