"""Play-test 3, Q6: signs on the Rust client of a server game, against our `mc_serve` (the harness of check_multiplayer_net.py).

  place   a sign is placed (right click on the floor): packet 133 opens the editor, the typed text (two lines, Enter between them) goes out
          as packet 130 when the screen closes, the server keeps it and sends it back (the client's world has it, and a second session
          that joins gets it from the server)

Run: python -I tools/scripts/check_playtest_q6.py [--no-build]
"""
import argparse
import re
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as m  # noqa: E402
import testpar  # noqa: E402
import subprocess  # noqa: E402


def signs_of(text, name):
    """The `signs=[...]` field of the dump `name`: {(x, y, z): [four lines]}."""
    r = re.search(r"\[client\] dump " + re.escape(name) + r": .* signs=\[([^\]]*)\]", text)
    if not r:
        return None
    out = {}
    for item in filter(None, r.group(1).split(";")):
        pos, _, lines = item.partition(":")
        out[tuple(int(v) for v in pos.split(","))] = lines.split("|")
    return out


def scenario_place(run):
    # LWJGL codes: H 35, I 23, O 24, K 37, Enter 28; the character is the number after the code
    type_hi = ["key:35:72", "wait:2", "key:23:105", "wait:2", "key:28:13", "wait:2", "key:24:111", "wait:2", "key:37:107", "wait:3"]
    shot = (run.work / "place.png").as_posix()
    steps = ["untilitem:36", "wait:10", "slot:0", "dump:before", "use", "wait:15", "dump:open", *type_hi, "esc", "wait:25", "dump:after",
             # (the text faces north: back off that way and look at the sign from the front)
             "keys:b,10", "wait:5", "look:0,40", "wait:6", f"shot:{shot}", "quit"]
    a = m.start_player(run, "McSigner", steps, "place.log", gives=[(323, 1)])
    text = run.finish(a)
    print("place: before", signs_of(text, "before"), "after", signs_of(text, "after"))
    opened = re.search(r"\[client\] sign editor at (-?\d+),(-?\d+),(-?\d+)", text)
    run.check(Path(shot).exists(), "place: the sign was shot (the work dir's place.png)")
    print("place: shot", shot)
    run.check(opened is not None, "place: packet 133 opened the sign editor")
    after = signs_of(text, "after")
    run.check(not signs_of(text, "before"), "place: no sign before")
    run.check(bool(after) and any(v == ["Hi", "ok", "", ""] for v in after.values()), f"place: the sign has the typed text on the client ({after})")
    if opened and after:
        pos = tuple(int(v) for v in opened.groups())
        run.check(after.get(pos) == ["Hi", "ok", "", ""], f"place: the text is on the sign the editor was opened on {pos}")
    time.sleep(1.0)
    b = run.spawn("McSigner", "|".join(["wait:20", "dump:again", "quit"]), "place-b.log", game="game-b")
    tb = run.finish(b)
    again = signs_of(tb, "again")
    print("place: second session", again)
    run.check(bool(again) and any(v == ["Hi", "ok", "", ""] for v in again.values()), f"place: the server kept the text ({again})")


SCENARIOS = {"place": scenario_place}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--server", choices=("rust", "original"), default="rust")
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else []), cwd=ROOT, env=env, check=True)
    a.no_build = True
    run = m.Run(a)
    names = a.only.split(",") if a.only else list(SCENARIOS)
    for name in names:
        print(f"--- {name}")
        before = len(run.results)
        run.begin(name)
        try:
            SCENARIOS[name](run)
        except m.Abort as e:
            run.check(False, f"{name}: HARNESS ABORT: {e}")
        finally:
            tail = run.server.proc.text()[-2500:] if run.server else ""
            run.end()
        if any(not ok for ok, _ in run.results[before:]):
            print(f"\nserver log of {name} (tail):\n" + tail)
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print(f"\n{len(bad)} checks FAILED")
        return 1
    print("play-test Q6 client checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
