"""The visual oracle (DECISIONS D155): render fixed scenes with Mojang's ORIGINAL 1.6.4 client and with the Rust client,
and compare them pixel by pixel.

    python -I tools/scripts/screens.py oracle [-j N] [SCENE ...]   original client -> oracle/golden/screens/<scene>/
    python -I tools/scripts/screens.py rust [SCENE ...]     mc-client (release build) -> run/screens/<scene>/rust.png
    python -I tools/scripts/screens.py diff [SCENE ...]     mismatch % per scene, diff images run/screens/<scene>/diff.png
    python -I tools/scripts/screens.py all [SCENE ...]      rust + diff (the oracle capture is kept; re-run it explicitly)

diff / all end with `SCREENS OK n/n` (exit 0) or `SCREENS FAILED k of n: <names>` (exit 1). A scene fails when any pixel
differs above --tol, when its render or oracle file is missing, or (outlinedump scenes, D209) when the client's block
outline comparison did not cover every block of the original's outline.txt or found a difference (see diff_outline).
    MCR_CLIENT_FEATURES=perf-layer python -I tools/scripts/screens.py all    the same with the client's performance layer

Scenes are tools/screens/scenes/<name>.txt (key=value): seed, x y z (the player position = the eye), yaw, pitch,
time, weather (clear|rain|thunder), wait (ticks before the capture), anim (the pinned animation counter), and
opt.<key>=<value> lines for options.txt (vanilla's own option names; both clients read the same file).
RP1 (resource packs): packs=alpha,beta,gamma writes those fixture packs (tools/screens/scene_packs.py) into the game dir's resourcepacks/
for both clients (opt.skin=alpha.zip selects one at the start); respacks=<mouseX>:<mouseY> opens the Resource Packs screen over the
world, the mouse pinned; respackselect=<N> (Rust only) clicks entry N of that screen in the running game (0 = Default) instead of
starting with the pack selected; golden=<scene> compares with another scene's capture (the scene is not captured itself);
rustonly=1 (with golden=<scene> for the saved world): a Rust-only scene, left out of the default scene list and never compared.
rebuild=1 (oracle capture only, GFXFIX-3): once the world is saved the original compiles every render chunk again from its client world (`WorldRenderer.reload`) before the frame:
a chunk compiled while the light or the blocks round it were still changing keeps what it read until something marks it dirty, the port draws the world as it ends up.
(Every capture also writes clientlight.nbt, the light the original's chunks held, and the port's scene render reads that over the saved world's: the saved light is the server's.)
lookmask=1 (with rustonly=1 and golden=<scene>, GFXFIX-1): a Rust-only scene of an option that changes the look and is ON by default; it IS
compared with the golden scene's capture, in the default list, and passes when every pixel outside its mask= boxes is identical (the boxes
cover the item: only the item's pixels change). Every other scene runs with VANILLA_LOOK_ENV (such options off), so it compares vanilla with vanilla.
Menus (EXT-UI parity): optgui=options|controls|video:<mouseX>:<mouseY> opens vanilla's screen over the world (both clients; the Rust client also
takes ext[:<page>]), vanilla_menus=1 makes the Rust client draw Options / Video / Controls without its own entries (the oracle scenes menu_*
use it); env.<NAME>=<value> sets an environment variable for the Rust client only; zoomheld=1 (Rust only) counts the zoom key as held.
Also: partial (the pinned partial tick, default 0), lastx lasty lastz lastyaw lastpitch (the camera at the last tick; the
frame is drawn between it and x y z yaw pitch at `partial`, default = the camera: no interpolation), width / height (the window),nametags=1 (the GUI counts as displayed, so name tags are drawn; no HUD,
no hand), world=<name> (a synthetic world of tools/screens/build_world.py), and entities (D170):

    e<N>=<kind> <x> <y> <z> key=value ...      N counts from 1; x y z = the feet (a painting: its wall block)

Kinds: pig cow mooshroom sheep chicken wolf zombie pigman skeleton creeper spider slime magmacube enderman ghast blaze
villager irongolem snowgolem squid bat horse witch ocelot silverfish cavespider player item xporb arrow tnt painting snowball egg pearl xpbottle potion
fireball smallfireball crystal eye wither witherskull knot (a lead's knot: x y z = the fence post's block). Keys (both SceneEntities.java / SceneKinds.java and crates/client/src/scene_entities.rs read them):
yaw pitch body head swing amount attack hurt death ticks air onfire invisible age (negative: baby), px py pz and lyaw lbody
lhead lpitch lamount lattack (the previous tick's values, for partial > 0), held boots legs chest helmet (item ids),
kind state (saddled color sheared eat flap flapspeed tamed sitting angry begging collar hp wet shaking shake roll baby
villager converting powered fuse wither size block charging fire profession attackticks rose tentacle bodypitch bodyroll
roosting htype variant armor flags rear sneak sprint cat name bob stuck nid cname cnamevisible ride id count dmg hover xp rt shake
motive dir potion invul (a wither's summoning timer) charged (a wither skull) leash=<N> (a mob held by entity N's lead)). The entity is built client-side from the original's classes, pinned after every client tick, and the
port builds frozen entities from the same lines. `entities.txt` of a capture lists the original's light level per entity.

Particles (D178): `p<N>=<factory name> x y z vx vy vz [age=A] [fresh=1]`, `p<N>=break x y z [id meta]` and `p<N>=mine x y z face`;
`pmath` / `pmgr` / `pworld` / `popt` seed Math.random() / the manager's Random / the client world's Random and set the particles
option while they are made. The capture recovers every particle's own Random seed (particles.txt, copied next to chunks.txt) and
freezes them as constructed (age A < lifetime, lastX / Y / Z = position unless fresh); the port makes the same particles with
those seeds and never ticks them. Not freezable: hugeexplosion / lava (their ticks make more particles), bubble / suspended
(removed in their first tick outside water).

The oracle capture (tools/screens/SceneShot.java, compiled against the named jar and remapped to official names like
the oracle probes) starts a creative singleplayer world on the integrated server (offline session, loopback only),
pins the camera / time / animation counters / torch flicker / partial tick, waits for the chunk renderer to finish,
reads the frame with glReadPixels and saves the world: oracle/golden/screens/<scene>/{vanilla.png,chunks.txt,world/}
(Mojang-derived output: gitignored, never commit). The Rust side renders that saved world with `mc-client --scene`.
"""
import os
import re
import shutil
import threading
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import golden_paths  # noqa: E402
import oracle as o  # noqa: E402
import screendiff  # noqa: E402
import setup_reference as s  # noqa: E402
import testpar  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "screens"))
import scene_packs  # noqa: E402
import menu_saves  # noqa: E402

SRC = s.ROOT / "tools" / "screens"
SCENES = SRC / "scenes"
BUILD = SRC / "build"
GOLD = o.GOLDEN / "screens"  # captures go here: the worktree's overlay (golden_paths.py), the shared dir in the main checkout
GOLD_SHARED = golden_paths.shared_dir(s.ROOT) / "screens"  # a scene without an overlay copy is read from here
RUN = s.ROOT / "run" / "screens"
VERBOSE = False

# The renderer default is Vulkan since VULKAN-DEFAULT (2026-11-09): the scenes compare against the original's OpenGL pictures, so they name gl.
# A caller's own MC_GFX_RENDERER (the vk_*.py scripts set it in os.environ) and a scene's `env.MC_GFX_RENDERER=` line still win.
GL_REFERENCE_ENV = {"MC_GFX_RENDERER": "gl"}

# Look-changing options that are ON by default in the Rust client: every scene runs with them off (before its own `env.` lines), so a parity
# scene still compares vanilla against vanilla. The scenes of the option itself set `env.<name>=on` (GFXFIX-1: Item Model Fix). One entry
# per such option, in both spellings (MC_OPT_<KEY> beats the old variable).
VANILLA_LOOK_ENV = {"MC_OPT_ITEM_MODEL_FIX": "off", "MC_ITEM_MODEL_FIX": "0",
                    # ST-3: the Content Packs button on Create / Edit World
                    "MC_OPT_CONTENT_PACKS": "off",
                    # TAB-PING: the ping number in the tab list
                    "MC_OPT_TAB_PING_NUMBER": "off",
                    # BP-3: the modern F3 layout (the scenes with debug=1 compare 1.6.4's text)
                    "MC_OPT_BP_MODERN_F3": "off",
                    # BP-4: the modern statistics screen (the stats scenes compare 1.6.4's screen; the xui_stats_modern scenes set it on)
                    "MC_OPT_MODERN_STATS_SCREEN": "off",
                    # the Backports master switch: new blocks grow the block atlas (stained glass, observers ...)
                    "MC_OPT_BACKPORTS": "off",
                    # vk_gpu_occlusion (default on): phase 2 changes the draw order, so two coplanar faces of different sections can tie differently
                    # in a few pixels; the Vulkan scenes run without it so they stay deterministic (occlusion_diff.py is its own picture gate)
                    "MC_OPT_VK_GPU_OCCLUSION": "off",
                    # connected_textures (one switch, default on since 2026-11-04): glass scenes compare 1.6.4's unconnected glass
                    "MC_GFX_CONNECTED_TEXTURES": "off",
                    # clear_glass_water (default on since 2026-11-04): water draws its faces against glass as in 1.6.4
                    "MC_GFX_CLEAR_GLASS_WATER": "off",
                    # translucent_sort (default on since 2026-11-04): the translucent layer sorted back to front without the depth-only pass
                    "MC_GFX_TRANSLUCENT_SORT": "off"}

# fixed for every capture (scenes may override): no sound, no pause when the window is not focused, no view bobbing,
# no particles (rain splashes and smoke spawn from unseeded Randoms: not reproducible)
BASE_OPTIONS = {
    "music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "fov": "0.0", "gamma": "0.0",
    "viewDistance": "1", "guiScale": "0", "particles": "2", "fancyGraphics": "true", "ao": "2", "clouds": "true",
    "fpsLimit": "1", "anaglyph3d": "false", "advancedOpengl": "false", "enableVsync": "false", "fullscreen": "false",
    "difficulty": "0", "skin": "Default", "lang": "en_US",
}



no_activate = bgproc.no_activate  # (kept for the scripts that import it; the one helper is bgproc.py)

def load_scene(name):
    path = SCENES / f"{name}.txt"
    keys, opts = {}, dict(BASE_OPTIONS)
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        k, _, v = line.partition("=")
        k, v = k.strip(), v.strip()
        if k.startswith("opt."):
            opts[k[4:]] = v
        else:
            keys[k] = v
    return path, keys, opts


def write_options(game_dir, opts):
    game_dir.mkdir(parents=True, exist_ok=True)
    (game_dir / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")


def compile_shot():
    classes = BUILD / "classes"
    s.clear_dir(BUILD)
    classes.mkdir(parents=True, exist_ok=True)
    o.nested_tiny()
    libs = [str(p) for p in s.library_jars()]
    srcs = [*(str(p) for p in sorted(SRC.glob("*.java"))), *(str(p) for p in o.COMMON_SRC.rglob("*.java"))]
    subprocess.run([str(s.JDK8 / "bin" / "javac"), "-encoding", "UTF-8", "-nowarn",
                    "-cp", os.pathsep.join([str(o.NAMED), *libs]), "-d", str(classes), *srcs], check=True)
    jar = BUILD / "sceneshot-official.jar"
    o.remap_to_official(classes, [str(o.NAMED), *libs], jar)
    return os.pathsep.join([str(jar), str(s.GAME / "client.jar"), *libs])


def patch_level_spawn(level_dat, x, y, z):
    """`SpawnX` / `SpawnY` / `SpawnZ` of a gzipped level.dat (int tags) set to x, y, z."""
    import gzip
    raw = bytearray(gzip.decompress(Path(level_dat).read_bytes()))
    for name, v in (("SpawnX", x), ("SpawnY", y), ("SpawnZ", z)):
        key = b"\x03\x00\x06" + name.encode()
        at = raw.find(key)
        if at < 0:
            raise SystemExit(f"{level_dat}: no {name} tag")
        raw[at + len(key):at + len(key) + 4] = int(v).to_bytes(4, "big", signed=True)
    Path(level_dat).write_bytes(gzip.compress(bytes(raw)))


_WORLD_LOCKS = {}
_WORLDS_BUILT = set()


def capture(cp, name):
    path, keys, opts = load_scene(name)
    if "golden" in keys:
        print(f"{name}: compared with the capture of {keys['golden']}, nothing to capture")
        return
    game = s.ROOT / "run" / "screens-vanilla" / name
    if game.exists():
        shutil.rmtree(game)
    write_options(game, opts)
    if "menu" in keys:
        return capture_menu(cp, name, path, keys, game)
    if "packs" in keys:
        scene_packs.build(game, keys["packs"].split(","))
    if "world" in keys:
        # a synthetic world (tools/screens/build_world.py): the original server loads this save instead of generating
        built = RUN / "worlds" / keys["world"]
        # built once per run under a per-world lock: scenes captured in parallel (-j) share the world and must not
        # delete it while another scene copies it
        with _WORLD_LOCKS.setdefault(keys["world"], threading.Lock()):
            if keys["world"] not in _WORLDS_BUILT:
                if built.exists():
                    shutil.rmtree(built)
                subprocess.run([sys.executable, "-I", str(SRC / "build_world.py"), keys["world"], str(built)], check=True)
                _WORLDS_BUILT.add(keys["world"])
        shutil.copytree(built, game / "saves" / keys.get("save", "scene"))
        if "spawn" in keys:
            # spawn=x,y,z (INTERACT-AUDIT): the world spawn of this scene's copy: the player logs in near it (no far teleport: the entity tracker of the
            # original sends no mob to a player who was teleported far)
            patch_level_spawn(game / "saves" / keys.get("save", "scene") / "level.dat", *[int(float(v)) for v in keys["spawn"].split(",")])
    out = GOLD / name
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx1G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={o.NESTED_TINY}",
           "-cp", cp, "screens.SceneShot", str(path), str(game), str(s.ASSETS / "virtual" / "legacy"), str(out / "vanilla.png")]
    t = time.time()
    r = bgproc.run_background(cmd, cwd=game, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (out / "client.log").write_text(r.stdout, encoding="utf-8")
    if not (out / "vanilla.png").exists():
        print(r.stdout[-3000:])
        raise SystemExit(f"{name}: no capture (exit {r.returncode})")
    save = game / "saves" / keys.get("save", "scene")
    shutil.copytree(save, out / "world")
    shutil.copy(game / "options.txt", out / "options.txt")
    if not (out / "chunks.txt").read_text(encoding="utf-8").strip():
        raise SystemExit(f"{name}: empty chunks.txt (the capture crashed before writing it?)")
    missing, total = saved_chunks_missing(out)
    if total and missing * 2 > total:  # (GFXFIX-3: a capture under load saved the world before its chunks were written: the port would draw a void)
        raise SystemExit(f"{name}: {missing} of {total} chunks of chunks.txt are not in the saved world (the save was cut short; capture again, with fewer jobs)")
    print(f"{name}: vanilla capture in {time.time() - t:.0f} s -> {out / 'vanilla.png'}")


def saved_chunks_missing(out):
    """(chunks of chunks.txt the saved world has no data for, chunks of chunks.txt): the region files' offset tables."""
    import struct
    missing = total = 0
    heads = {}
    for line in (out / "chunks.txt").read_text(encoding="utf-8").splitlines():
        p = line.split()
        if len(p) != 2 or not all(v.lstrip("-").isdigit() for v in p):
            continue
        cx, cz = int(p[0]), int(p[1])
        total += 1
        f = out / "world" / "region" / f"r.{cx >> 5}.{cz >> 5}.mca"
        if f not in heads:
            heads[f] = f.read_bytes()[:4096] if f.exists() else b""
        h = heads[f]
        if len(h) < 4096 or struct.unpack(">I", h[((cx & 31) + (cz & 31) * 32) * 4:][:4])[0] == 0:
            missing += 1
    return missing, total


def prepare_menu_game(keys, game):
    """GUI-AUDIT: the game dir of a menu scene: its packs and saves (`saves=`, tools/screens/menu_saves.py), the same for both clients."""
    if "packs" in keys:
        scene_packs.build(game, keys["packs"].split(","))
    if "saves" in keys:
        menu_saves.build(game, keys["saves"])
    if "servers" in keys:
        menu_saves.build_servers(game, keys["servers"])


def capture_menu(cp, name, path, keys, game):
    """GUI-AUDIT: a `menu=<screen>` scene with the original client and no world (tools/screens/MenuShot.java)."""
    prepare_menu_game(keys, game)
    out = GOLD / name
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx1G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={o.NESTED_TINY}",
           "-cp", cp, "screens.MenuShot", str(path), str(game), str(s.ASSETS / "virtual" / "legacy"), str(out / "vanilla.png")]
    t = time.time()
    r = bgproc.run_background(cmd, cwd=game, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (out / "client.log").write_text(r.stdout, encoding="utf-8")
    if "probe" in keys:
        # a probe scene prints `LINKPROBE...` lines instead of a picture (the Rust client prints the same): they are the golden
        lines = [l for l in r.stdout.splitlines() if l.startswith("LINKPROBE")]
        if not lines or lines[-1] != "LINKPROBE done":
            print(r.stdout[-3000:])
            raise SystemExit(f"{name}: the probe did not finish (exit {r.returncode})")
        (out / "vanilla.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        print(f"{name}: vanilla probe, {len(lines) - 1} answers -> {out / 'vanilla.txt'}")
        return
    if not (out / "vanilla.png").exists():
        print(r.stdout[-3000:])
        raise SystemExit(f"{name}: no capture (exit {r.returncode})")
    shutil.copy(game / "options.txt", out / "options.txt")
    print(f"{name}: vanilla menu capture in {time.time() - t:.0f} s -> {out / 'vanilla.png'}")


def render_rust_menu(name, path, keys, opts, exe):
    """GUI-AUDIT: the Rust client on a `menu=` scene (`--menu`, crates/client/src/menu_scene.rs), in a game dir of its own."""
    game = RUN / name / "game"
    if game.exists():
        shutil.rmtree(game)
    write_options(game, opts)
    prepare_menu_game(keys, game)
    out = RUN / name / "rust.png"
    if out.exists():
        out.unlink()
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--menu", str(path),
           "--screenshot", str(out), "--frames", keys.get("frames", "6"), "--width", keys.get("width", "854"), "--height", keys.get("height", "480"),
           "--username", keys.get("username", "Oracle")]
    env = {**GL_REFERENCE_ENV, **os.environ, "MC_NO_FOCUS": "1", **VANILLA_LOOK_ENV}
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (RUN / name / "rust.log").write_text(r.stdout, encoding="utf-8")
    if "probe" in keys:
        lines = [l for l in r.stdout.splitlines() if l.startswith("LINKPROBE")]
        (RUN / name / "rust.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        return
    if not out.exists():
        print(r.stdout[-3000:])
        raise SystemExit(f"{name}: no Rust render (exit {r.returncode})")


def gold_dir(name):
    """The scene's golden dir: the own (overlay) copy when there is one, else the shared one. A `golden=<scene>` scene reads that
    scene's capture."""
    name = load_scene(name)[1].get("golden", name)
    own = GOLD / name
    return own if own.exists() or GOLD_SHARED == GOLD else GOLD_SHARED / name


def render_rust(name, exe):
    path, keys, opts = load_scene(name)
    if "menu" in keys:
        (RUN / name).mkdir(parents=True, exist_ok=True)
        return render_rust_menu(name, path, keys, opts, exe)
    gold = gold_dir(name)
    if not (gold / "world").exists():
        raise SystemExit(f"{name}: no oracle capture yet (run: screens.py oracle {name})")
    game = RUN / name / "game"
    if game.exists():
        shutil.rmtree(game)
    write_options(game, opts)
    if "packs" in keys:
        scene_packs.build(game, keys["packs"].split(","))
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    if (gold / "clientlight.nbt").exists():  # the light the original client's chunks held (GFXFIX-3; the saved world has the server's)
        shutil.copy(gold / "clientlight.nbt", game / "clientlight.nbt")
    if (gold / "particles.txt").exists():  # the seeds of the particles' own Randoms (D178)
        shutil.copy(gold / "particles.txt", game / "particles.txt")
    if (gold / "outline.txt").exists():  # the original's selection boxes (D209, the `outlinedump` scenes)
        shutil.copy(gold / "outline.txt", game / "outline.txt")
    out = RUN / name / "rust.png"
    if out.exists():
        out.unlink()
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path),
           "--screenshot", str(out), "--width", keys.get("width", "854"), "--height", keys.get("height", "480")]
    env = {**GL_REFERENCE_ENV, **os.environ, "MC_NO_FOCUS": "1", **VANILLA_LOOK_ENV}
    # `env.<NAME>=<value>` lines: environment variables of the Rust client only (e.g. env.MC_GFX_WEATHER_OPACITY=50; the original ignores them)
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    if "# offscreen" in (gold / "chunks.txt").read_text(encoding="utf-8"):
        env["MC_SCENE_FBO"] = "1"  # the original drew this scene into a framebuffer object (its window could not be that size)
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    (RUN / name / "rust.log").write_text(r.stdout, encoding="utf-8")
    if "outlinedump" in keys:
        # a shape check, not a picture: the client prints the differences and the summary (exit 3 on a difference)
        notes = 0
        for line in r.stdout.splitlines():
            if line.startswith("outline note"):
                notes += 1
            elif line.startswith("outline"):
                print(f"{name}: {line}")
        print(f"{name}: {notes} notes (blocks changed by a random tick, or keeping earlier bounds), see rust.log")
        return
    if not out.exists():
        print(r.stdout[-3000:])
        raise SystemExit(f"{name}: no Rust render (exit {r.returncode})")


def masks_of(name):
    # `mask=x0,y0,x1,y1` lines of a scene: pixel boxes left out of the diff (values that differ by nature, e.g. the fps)
    out = []
    for line in (SCENES / f"{name}.txt").read_text(encoding="utf-8").splitlines():
        if line.strip().startswith("mask="):
            out.append(tuple(int(v) for v in line.strip()[5:].split(",")))
    return out


def diff_outline(name):
    """An `outlinedump` scene (D209): the client compared the selection box of every block of the original's outline.txt
    in its own world and printed `outline dump: N blocks, B different` to rust.log. Passes when N is the original's block
    count (no block left out of the comparison) and B is 0. `outline note` lines are blocks the comparison skips by design
    (a random tick changed the block, or a block keeps the bounds of an earlier one): counted and printed, not failures."""
    gold, log = gold_dir(name) / "outline.txt", RUN / name / "rust.log"
    missing = [str(p) for p in (gold, log) if not p.exists()]
    if missing:
        print(f"{name:14} MISSING {', '.join(missing)}")
        return False
    want = sum(1 for line in gold.read_text(encoding="utf-8").splitlines() if len(line.split()) == 11)
    text = log.read_text(encoding="utf-8", errors="replace")
    summary = re.findall(r"^outline dump: (\d+) blocks, (\d+) different$", text, re.M)
    if not summary:
        print(f"{name:14} MISSING no `outline dump:` summary in {log} (the client crashed?)")
        return False
    got, bad = (int(v) for v in summary[-1])
    notes = len(re.findall(r"^outline note", text, re.M))
    ok = got == want and bad == 0
    print(f"{name:14} outline {got} of {want} blocks, {bad} different, {notes} not compared  {'ok' if ok else 'FAILED'}")
    if VERBOSE or not ok:
        for line in text.splitlines():
            if line.startswith("outline:"):
                print(f"    {line}")
    return ok


def diff_scene(name, tol):
    """One scene's verdict: True when it matches. Prints its line; a missing file or a size difference fails the scene."""
    if "outlinedump" in load_scene(name)[1]:
        return diff_outline(name)
    if "rustonly" in load_scene(name)[1] and "lookmask" not in load_scene(name)[1]:
        print(f"{name:14} rust-only scene, nothing to compare ({RUN / name / 'rust.png'})")
        return True
    if "probe" in load_scene(name)[1]:
        a, b = gold_dir(name) / "vanilla.txt", RUN / name / "rust.txt"
        if not (a.exists() and b.exists()):
            print(f"{name:14} MISSING {a if not a.exists() else b}")
            return False
        la, lb = a.read_text(encoding="utf-8").splitlines(), b.read_text(encoding="utf-8").splitlines()
        if la == lb:
            print(f"{name:14} probe: {len(la) - 1} answers identical")
            return True
        bad = [(x, y) for x, y in zip(la, lb) if x != y]
        print(f"{name:14} probe FAILED: {len(la)} lines against {len(lb)}, {len(bad)} differ; first: {bad[0] if bad else '-'}")
        return False
    a, b = gold_dir(name) / "vanilla.png", RUN / name / "rust.png"
    missing = [str(p) for p in (a, b) if not p.exists()]
    if missing:
        print(f"{name:14} MISSING {', '.join(missing)}")
        return False
    try:
        r = screendiff.compare(a, b, RUN / name / "diff.png", tol, masks_of(name))
    except SystemExit as e:  # screendiff refuses a size difference or a file it cannot read
        print(f"{name:14} FAILED {e}")
        return False
    print(f"{name:14} mismatch {r['mismatch']:7.3f}%  mean {r['mean']:6.3f}  max {r['max']:3}  {RUN / name / 'diff.png'}")
    if VERBOSE:
        for b in r["boxes"][:12]:
            print(f"    box x {b[0]}-{b[2]} y {b[1]}-{b[3]}: {b[4]} pixels")
    return r["pixels"] == 0


def summary(results):
    """results: [(scene, matches)]. Returns (the final line, exit code): 0 only when every scene matches."""
    n = len(results)
    if n == 0:
        return "SCREENS FAILED 0 of 0: no scenes", 1
    bad = [name for name, ok in results if not ok]
    if bad:
        return f"SCREENS FAILED {len(bad)} of {n}: {', '.join(bad)}", 1
    return f"SCREENS OK {n}/{n}", 0


def main(argv):
    if not argv or argv[0] not in ("oracle", "rust", "diff", "all"):
        print(__doc__)
        return 2
    cmd, names = argv[0], argv[1:]
    global VERBOSE
    tol, jobs = 0, 1
    if "-v" in names:
        names.remove("-v")
        VERBOSE = True
    if "-j" in names:
        i = names.index("-j")
        jobs = int(names[i + 1])
        del names[i:i + 2]
    if "--tol" in names:
        i = names.index("--tol")
        tol = int(names[i + 1])
        del names[i:i + 2]
    # (a `simlive=` scene logs live frames, not a still: check_crouch_live.py runs it by name)
    # (a `rustonly=1` scene has no oracle capture: it is rendered when named, e.g. the particle culling's bench scene part_storm)
    names = names or sorted(p.stem for p in SCENES.glob("*.txt") if "simlive=" not in p.read_text(encoding="utf-8") and ("rustonly=" not in p.read_text(encoding="utf-8") or "lookmask=" in p.read_text(encoding="utf-8")))
    if cmd == "oracle":
        cp = compile_shot()
        from concurrent.futures import ThreadPoolExecutor
        with ThreadPoolExecutor(jobs) as ex:
            for f in [ex.submit(capture, cp, n) for n in names]:
                f.result()
        return 0
    if cmd in ("rust", "all"):
        exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
        # MC_SCREENS_EXE=<path>: render with a client built elsewhere (the VM's cross build, `cross_build.py`), no cargo here
        # (user 2026-11-06: "my pc is for gpu tasks only")
        if os.environ.get("MC_SCREENS_EXE"):
            exe = Path(os.environ["MC_SCREENS_EXE"])
        else:
            env = testpar.cargo_env()
            # MCR_CLIENT_FEATURES=perf-layer: the client with the performance layer (PERF.md round 2)
            feats = os.environ.get("MCR_CLIENT_FEATURES", "")
            subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client"] + (["--features", feats] if feats else []),
                           cwd=s.ROOT, env=env, check=True)
        for n in names:
            render_rust(n, exe)
    if cmd in ("diff", "all"):
        results = [(n, diff_scene(n, tol)) for n in names]
        line, rc = summary(results)
        print(line, flush=True)
        return rc
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
