"""Vanilla-export check for the scoreboard (D226): the world mc_serve saves, with objectives, scores, display slots and a
team made through the console, loads in the ORIGINAL 1.6.4 server (`scoreboard ... list` shows it), which then changes a
score and saves the data file again; the file it writes must hold the state both servers had.

Run: cargo build --release -p mc-server && python -I tools/scripts/check_scoreboard_export.py [--seed N]
Needs vendor-private/1.6.4/server.jar and tools/jdk/zulu8. Works in a gitignored run/ folder. Runs on Windows and Linux.
"""
import argparse
import gzip
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
from check_world_export import free_ports, nbt  # noqa: E402

EXE = ".exe" if sys.platform == "win32" else ""


def run_with_commands(cmd, marker, commands, cwd=None, gap=0.5):
    """Runs cmd; once a line with marker appears types the commands (a pause between them), then stop."""
    p = bgproc.popen_game(cmd, cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    out = []

    def feed():
        for c in commands + ["stop"]:
            time.sleep(gap)
            try:
                p.stdin.write(c + "\n")
                p.stdin.flush()
            except OSError:
                return

    started = False
    for line in p.stdout:
        out.append(line)
        if marker in line and not started:
            started = True
            threading.Thread(target=feed, daemon=True).start()
    p.wait(timeout=600)
    return "".join(out)


def read_dat(path):
    data = gzip.decompress(Path(path).read_bytes())
    root, _ = nbt(data, 3 + int.from_bytes(data[1:3], "big"), 10)
    return root["data"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=3)
    a = ap.parse_args()
    work = ROOT / "run" / "scoreboard-export"
    shutil.rmtree(work, ignore_errors=True)
    (work / "orig").mkdir(parents=True)
    exe = Path(os.environ["MC_SERVE"]) if "MC_SERVE" in os.environ else ROOT / "target" / "release" / ("mc_serve" + EXE)
    setup = [
        "scoreboard objectives add kills dummy Kills",
        "scoreboard objectives add hp health",
        "scoreboard objectives add deaths deathCount Deaths",
        "scoreboard objectives setdisplay sidebar kills",
        "scoreboard objectives setdisplay belowName hp",
        "scoreboard players set Alice kills 5",
        "scoreboard players set Bob kills 7",
        "scoreboard players set Alice deaths 2",
        "scoreboard teams add red Red",
        "scoreboard teams join red Alice Bob",
        "scoreboard teams option red color red",
        "scoreboard teams option red friendlyfire false",
        "save-all",
    ]
    ours_port, orig_port = free_ports(2)
    out = run_with_commands([str(exe), "--world", str(work / "ours"), "--seed", str(a.seed), "--port", str(ours_port)], "Done.", setup, gap=0.4)
    assert "Stopping the server" in out, out
    ours = work / "ours" / "data" / "scoreboard.dat"
    assert ours.exists(), "mc_serve wrote no data/scoreboard.dat:\n" + out
    shutil.copytree(work / "ours", work / "orig" / "world")
    (work / "orig" / "server.properties").write_text(f"online-mode=false\nserver-port={orig_port}\nlevel-name=world\n")
    java = ROOT / "tools" / "jdk" / "zulu8" / "bin" / ("java" + EXE)
    jar = ROOT / "vendor-private" / "1.6.4" / "server.jar"
    check = [
        "scoreboard objectives list",
        "scoreboard players list",
        "scoreboard players list Alice",
        "scoreboard teams list",
        "scoreboard teams list red",
        "scoreboard players set Alice kills 6",
        "save-all",
    ]
    log = run_with_commands([str(java), "-Xmx1G", "-cp", str(jar), "net.minecraft.server.MinecraftServer", "nogui"], "Done (", check, cwd=work / "orig", gap=1.0)
    print(*[l for l in log.splitlines() if "scoreboard" in l.lower() or "Showing" in l or "Alice" in l or "Bob" in l or "red" in l.lower()][:40], sep="\n")
    ok = True

    def need(cond, what):
        nonlocal ok
        if not cond:
            print("MISSING:", what)
            ok = False

    need("kills" in log and "Kills" in log, "the original lists the objective kills (display name Kills)")
    need("hp" in log and "deaths" in log, "the original lists the objectives hp and deaths")
    need("Alice" in log and "Bob" in log, "the original lists the score owners")
    need("red" in log and "Red" in log, "the original lists the team red")
    data = read_dat(work / "orig" / "world" / "data" / "scoreboard.dat")
    scores = {(s["Name"], s["Objective"]): s["Score"] for s in data["PlayerScores"]}
    need(scores.get(("Alice", "kills")) == 6, f"Alice's kills 6 in the file the original wrote: {scores}")
    need(scores.get(("Bob", "kills")) == 7, "Bob's kills 7")
    need(scores.get(("Alice", "deaths")) == 2, "Alice's deaths 2")
    need({o["Name"]: o["CriteriaName"] for o in data["Objectives"]} == {"kills": "dummy", "hp": "health", "deaths": "deathCount"}, "the objectives and criteria")
    need(data.get("DisplaySlots") == {"slot_1": "kills", "slot_2": "hp"}, f"the display slots: {data.get('DisplaySlots')}")
    team = data["Teams"][0] if data.get("Teams") else {}
    need(team.get("Name") == "red" and team.get("DisplayName") == "Red" and team.get("Prefix") == "§c" and team.get("Suffix") == "§r", f"the team: {team}")
    need(sorted(team.get("Players", [])) == ["Alice", "Bob"] and team.get("AllowFriendlyFire") == 0 and team.get("SeeFriendlyInvisibles") == 1, "the team's members and flags")
    print("OK: the original loads our scoreboard.dat, shows it, changes it and saves it again" if ok else "FAILED")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
