"""The live check of the in-game Extensions screens (slices VK-UI, SET-3): open the screens, change values, restart, the values are kept.

    python -I tools/scripts/check_vk_ui_live.py [--exe EXE] [--keep]

Runs the Rust client (default: `target-vk/release/mc-client.exe`, a build with `--features vulkan`, so nothing is greyed) several times on one game
folder with a `rust-extensions.txt` of format 2 (SET-2 / SET-5: the one settings file, only the values that differ from the default, so what the
screens set is read back from it and a key at its default is not listed):

  1. `--open video` with `MC_MENU_DO` steps: the render distance and frame rate sliders of Video Settings; then `--open ext` (the Extensions hub, SET-3)
     with steps through Performance (Frame Rate..., Vulkan...), Video (Sky & Clouds..., Fog... with the curve editor: add, move, remove a point) and
     Low-End > Particles, Done all the way back;
  2. a second start on the same file, `--open ext:details` / `fog` / `video` / `curve` / ..., one picture each (`--screenshot`): the screens show what step 1 set;
  3. the file the game wrote is checked key by key (and options.txt's `viewDistance`: the preset nearest to the slider), then the same with the OpenGL
     client (`--gl-exe`, default `target/release/mc-client.exe`): the slider's range is 2 to 16, a preset's distance writes no `render_distance_gl`.

Prints `LIVE CHECK OK` (exit 0) or what differs. The pictures stay in the temporary folder printed first (`--keep` keeps the folder).
"""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import setup_reference as s  # noqa: E402

# Video Settings: the render distance slider (Vulkan: 2 + round(0.5 * 30) = 17 chunks), then Rust Graphics... (the Extensions Video page) and its Done back here
VIDEO_STEPS = ["screen:rd=0.5", "screen:rust", "screen:done", "screen:done"]

# the Extensions hub (SET-3)
EXT_STEPS = [
    # Performance > Frame Rate: Frame Limiter (a choice); Performance > Vulkan: Vulkan Tier, a restart-only key
    "screen:Performance...", "screen:Frame Rate...", "screen:Frame Limiter", "screen:Done", "screen:Vulkan...", "screen:Vulkan Tier", "screen:Done", "screen:Done",
    # Video > Sky & Clouds: two toggles
    "screen:Video...", "screen:Sky & Clouds...", "screen:Sky", "screen:Clouds", "screen:Done",
    # Video > Fog: preset start, the scale, then the curve editor (its first edit makes the mode a custom curve)
    "screen:Fog...", "screen:Fog Mode", "screen:Fog Start", "screen:Fog Scale=0.4", "screen:Edit Fog Curve...",
    "screen:add:0.5,0.9", "screen:add:0.8,0.2", "screen:move:1,0.3,0.5", "screen:remove:2", "screen:done", "screen:Done",
    "screen:Done",  # Video
    # Low-End > Particles: a percentage slider
    "screen:Low-End...", "screen:Particles...", "screen:Smoke=0.35", "screen:Done", "screen:Done",
    "screen:Done",  # the hub
]

# what the file must say afterwards (the file below changes in exactly these keys)
WANT = {
    "renderer": "vulkan",
    "vk_tier": "baseline",
    "fps_limit": "80",
    "frame_limiter": "vanilla",
    "particle_amount_smoke": "35",
    "sky": "off",
    "clouds": "off",
    "fog_scale": "1.75",
    "fog_mode": "curve",
    "fog_start": "0.6",
    "fog_curve": "0:0,0.3:0.5,0.8:0.2,1:1",
    "render_distance": "17",
}
# keys the run must leave alone: at their default, so the file does not list them (format 2 lists only what differs)
SAME = ["particle_culling", "stars", "gpu_culling", "particle_amount_crit"]

FORMAT_HEADER = "# Rust client extensions (format 2)"

# the file the launcher keeps (SET-5): format 2, only non-defaults; `render_distance` has no default (the game's own option decides)
START_FILE = f"""{FORMAT_HEADER}
renderer=vulkan
render_distance=12
"""


def run(exe, game, args, menu_do=None, frames=40):
    env = {k: v for k, v in os.environ.items() if not k.startswith(("MC_GFX_", "MC_OPT_"))}
    env.update({"MC_NO_FOCUS": "1"})
    if menu_do:
        env["MC_MENU_DO"] = "|".join(menu_do)
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--extensions", str(game / "rust-extensions.txt"),
           "--width", "854", "--height", "480", "--frames", str(frames)] + args
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    return r.stdout


def parse(text):
    out = {}
    for line in text.splitlines():
        if line.strip() and not line.startswith("#") and "=" in line:
            k, v = line.split("=", 1)
            out[k.strip()] = v.strip()
    return out


def view_distance(game):
    """`viewDistance` of options.txt (vanilla's preset, 0 Far .. 3 Tiny)."""
    for line in (game / "options.txt").read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("viewDistance:"):
            return line.split(":", 1)[1].strip()
    return None


def gl_run(exe, tmp, problems):
    """The OpenGL client: the slider runs 2 to 16, a preset's distance writes no key, the others write `render_distance_gl`."""
    game = tmp / "game-gl"
    game.mkdir()
    (game / "rust-extensions.txt").write_text(START_FILE.replace("renderer=vulkan\n", ""), encoding="utf-8")
    # 0.6 of 2..16 = 2 + round(8.4) = 10 chunks (not a preset: the key; the nearest preset is Normal, 1)
    run(exe, game, ["--open", "video", "--screenshot", str(tmp / "gl1.png")], menu_do=["screen:rd=0.6", "screen:done"], frames=150)
    got = parse((game / "rust-extensions.txt").read_text(encoding="utf-8"))
    if got.get("render_distance_gl") != "10" or got.get("render_distance") != "12":
        problems.append(f"GL 10 chunks: render_distance_gl={got.get('render_distance_gl')!r} render_distance={got.get('render_distance')!r}")
    if view_distance(game) != "1":
        problems.append(f"GL 10 chunks: viewDistance {view_distance(game)!r}, wanted 1 (Normal)")
    # 0.43 of 2..16 = 2 + round(6.02) = 8 chunks: a preset (Normal): no key any more
    run(exe, game, ["--open", "video", "--screenshot", str(tmp / "gl2.png")], menu_do=["screen:rd=0.43", "screen:done"], frames=150)
    got = parse((game / "rust-extensions.txt").read_text(encoding="utf-8"))
    if "render_distance_gl" in got:
        problems.append(f"GL 8 chunks (Normal) still has render_distance_gl={got['render_distance_gl']}")
    if view_distance(game) != "1":
        problems.append(f"GL 8 chunks: viewDistance {view_distance(game)!r}, wanted 1")
    # 1.0 = 16 chunks = Far
    run(exe, game, ["--open", "video", "--screenshot", str(tmp / "gl3.png")], menu_do=["screen:rd=1.0", "screen:done"], frames=150)
    if view_distance(game) != "0" or "render_distance_gl" in parse((game / "rust-extensions.txt").read_text(encoding="utf-8")):
        problems.append("GL 16 chunks is not Far without a key")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target-vk" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--gl-exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--keep", action="store_true")
    a = ap.parse_args()
    tmp = Path(tempfile.mkdtemp(prefix="vkui-live-"))
    game = tmp / "game"
    game.mkdir()
    print(f"[live] folder {tmp}", flush=True)
    problems = []
    try:
        (game / "rust-extensions.txt").write_text(START_FILE, encoding="utf-8")
        log = run(a.exe, game, ["--open", "video", "--screenshot", str(tmp / "step1a.png")], menu_do=VIDEO_STEPS, frames=8 * len(VIDEO_STEPS) + 100)
        log += run(a.exe, game, ["--open", "ext", "--screenshot", str(tmp / "step1b.png")], menu_do=EXT_STEPS, frames=8 * len(EXT_STEPS) + 100)
        (tmp / "step1.log").write_text(log, encoding="utf-8")
        if "no such button" in log or "no such step" in log or "panicked" in log:
            problems.append("step 1: " + "; ".join(l for l in log.splitlines() if "no such" in l or "panicked" in l))
        text = (game / "rust-extensions.txt").read_text(encoding="utf-8")
        if not text.startswith(FORMAT_HEADER):
            problems.append(f"the file does not start with the format 2 header: {text.splitlines()[0]!r}")
        got = parse(text)
        for k, v in WANT.items():
            if got.get(k) != v:
                problems.append(f"{k}: file has {got.get(k)!r}, wanted {v!r}")
        for k in SAME:
            if k in got:
                problems.append(f"{k}: file lists {got[k]!r}, but the key is at its default and must not be listed")
        # restart: the screens show what was set
        for page in ("details", "fog", "video", "curve", "performance", "vulkan", "frame rate", "particles"):
            log = run(a.exe, game, ["--open", f"ext:{page}", "--screenshot", str(tmp / f"step2_{page.replace(chr(32), chr(95))}.png")], frames=40)
            if "panicked" in log:
                problems.append(f"step 2 {page}: panicked")
        if view_distance(game) != "0":
            problems.append(f"Vulkan 17 chunks: viewDistance {view_distance(game)!r}, wanted 0 (Far, the nearest preset)")
        gl_run(a.gl_exe, tmp, problems)
        # a second start that changes nothing leaves the file alone (no second write)
        before = (game / "rust-extensions.txt").read_text(encoding="utf-8")
        if parse(before) != got:
            problems.append("a start that edits nothing changed the file")
    finally:
        pass
    print(f"[live] pictures: {tmp}", flush=True)
    for p in problems:
        print("[live] FAIL", p)
    if not problems:
        print("LIVE CHECK OK")
    if not a.keep and not problems:
        pass
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
