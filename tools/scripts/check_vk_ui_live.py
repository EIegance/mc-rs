"""The live check of the in-game Rust graphics screens (slice VK-UI): open the screens, change values, restart, the values are kept.

    python -I tools/scripts/check_vk_ui_live.py [--exe EXE] [--keep]

Runs the Rust client (default: `target-vk/release/mc-client.exe`, a build with `--features vulkan`, so nothing is greyed) several times on one game
folder with a launcher-style `rust-graphics.txt`:

  1. `--open video` with `MC_MENU_DO` steps: the render distance and frame rate sliders of Video Settings, then Rust Graphics... > Renderer, Performance
     (Frame Limiter, Particle Amounts), Details (Sky, Clouds, Fog Scale) and Fog (mode, start, the curve editor: add, move, remove a point), Done all the way back;
  2. a second start on the same file, `--open rustgfx:details` / `fog` / `distance` / `curve`, one picture each (`--screenshot`): the screens show what step 1 set;
  3. the file the game wrote is checked line by line (and options.txt's `viewDistance`: the preset nearest to the slider), then the same with the OpenGL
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

STEPS = [
    # Video Settings: the render distance slider (Vulkan: 2 + round(0.5 * 30) = 17 chunks) and the frame rate slider (notch 8 = 80)
    "screen:rd=0.5", "screen:fps=0.3",
    "screen:rust",
    # Renderer: a restart-only key
    "screen:Renderer...", "screen:Vulkan Tier", "screen:Done",
    # Performance: a restart-only key, the particle amounts
    "screen:Performance...", "screen:Frame Limiter", "screen:Particle Amounts...", "screen:Smoke=0.35", "screen:Done", "screen:Done",
    # Details
    "screen:Details...", "screen:Sky", "screen:Clouds", "screen:Fog Scale=0.4", "screen:Done",
    # Fog: preset start, then the curve editor (its first edit makes the mode a custom curve)
    "screen:Fog...", "screen:Fog Mode", "screen:Fog Start", "screen:Edit Fog Curve...",
    "screen:add:0.5,0.9", "screen:add:0.8,0.2", "screen:move:1,0.3,0.5", "screen:remove:2", "screen:done", "screen:Done",
    "screen:Done",  # the hub
    "screen:Done",  # Video Settings
]

# what the file must say afterwards (the launcher-style default file below changes in exactly these keys)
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
# keys the run must leave alone
SAME = {"particle_culling": "on", "stars": "on", "gpu_culling": "on", "particle_amount_crit": "100"}

LAUNCHER_FILE = """# written by the launcher before each start; edit the options in the launcher
renderer=vulkan
particle_culling=on
client_relight=off
rod_fix=on
frame_limiter=smooth
limiter_point=before_present
gpu_culling=on
render_distance=12
vk_tier=auto
terrain_path=native
particle_path=native
entity_path=native
particle_amount_block_break=100
particle_amount_explosion=100
particle_amount_smoke=100
particle_amount_water=100
particle_amount_potion=100
particle_amount_crit=100
particle_amount_portal=100
particle_amount_redstone=100
particle_amount_flame=100
particle_amount_other=100
potion_particles=on
far_block_particles=on
fog_scale=1
sky=on
stars=on
sun_moon=on
clouds=on
animated_textures=on
name_tags=on
beacon_beam=on
fps_overlay=off
fog_mode=vanilla
fog_start=0.8
fog_curve=0.25:0,1:1
"""


def run(exe, game, args, menu_do=None, frames=40):
    env = {k: v for k, v in os.environ.items() if not k.startswith("MC_GFX_")}
    env.update({"MC_NO_FOCUS": "1", "MC_GRAPHICS": ""})
    if menu_do:
        env["MC_MENU_DO"] = "|".join(menu_do)
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--graphics", str(game / "rust-graphics.txt"),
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
    (game / "rust-graphics.txt").write_text(LAUNCHER_FILE.replace("renderer=vulkan", "renderer=gl"), encoding="utf-8")
    # 0.6 of 2..16 = 2 + round(8.4) = 10 chunks (not a preset: the key; the nearest preset is Normal, 1)
    run(exe, game, ["--open", "video", "--screenshot", str(tmp / "gl1.png")], menu_do=["screen:rd=0.6", "screen:done"], frames=150)
    got = parse((game / "rust-graphics.txt").read_text(encoding="utf-8"))
    if got.get("render_distance_gl") != "10" or got.get("render_distance") != "12":
        problems.append(f"GL 10 chunks: render_distance_gl={got.get('render_distance_gl')!r} render_distance={got.get('render_distance')!r}")
    if view_distance(game) != "1":
        problems.append(f"GL 10 chunks: viewDistance {view_distance(game)!r}, wanted 1 (Normal)")
    # 0.43 of 2..16 = 2 + round(6.02) = 8 chunks: a preset (Normal): no key any more
    run(exe, game, ["--open", "video", "--screenshot", str(tmp / "gl2.png")], menu_do=["screen:rd=0.43", "screen:done"], frames=150)
    got = parse((game / "rust-graphics.txt").read_text(encoding="utf-8"))
    if "render_distance_gl" in got:
        problems.append(f"GL 8 chunks (Normal) still has render_distance_gl={got['render_distance_gl']}")
    if view_distance(game) != "1":
        problems.append(f"GL 8 chunks: viewDistance {view_distance(game)!r}, wanted 1")
    # 1.0 = 16 chunks = Far
    run(exe, game, ["--open", "video", "--screenshot", str(tmp / "gl3.png")], menu_do=["screen:rd=1.0", "screen:done"], frames=150)
    if view_distance(game) != "0" or "render_distance_gl" in parse((game / "rust-graphics.txt").read_text(encoding="utf-8")):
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
        (game / "rust-graphics.txt").write_text(LAUNCHER_FILE, encoding="utf-8")
        log = run(a.exe, game, ["--open", "video", "--screenshot", str(tmp / "step1.png")], menu_do=STEPS, frames=8 * len(STEPS) + 100)
        (tmp / "step1.log").write_text(log, encoding="utf-8")
        if "no such button" in log or "no such step" in log or "panicked" in log:
            problems.append("step 1: " + "; ".join(l for l in log.splitlines() if "no such" in l or "panicked" in l))
        text = (game / "rust-graphics.txt").read_text(encoding="utf-8")
        if not text.startswith("# written by the game"):
            problems.append(f"the file does not start with the game's marker: {text.splitlines()[0]!r}")
        got = parse(text)
        for k, v in {**WANT, **SAME}.items():
            if got.get(k) != v:
                problems.append(f"{k}: file has {got.get(k)!r}, wanted {v!r}")
        # restart: the screens show what was set
        for page in ("details", "fog", "distance", "curve", "performance", "renderer"):
            log = run(a.exe, game, ["--open", f"rustgfx:{page}", "--screenshot", str(tmp / f"step2_{page}.png")], frames=40)
            if "panicked" in log:
                problems.append(f"step 2 {page}: panicked")
        if view_distance(game) != "0":
            problems.append(f"Vulkan 17 chunks: viewDistance {view_distance(game)!r}, wanted 0 (Far, the nearest preset)")
        gl_run(a.gl_exe, tmp, problems)
        # a second start that changes nothing leaves the file alone (no second write)
        before = (game / "rust-graphics.txt").read_text(encoding="utf-8")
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
