#!/usr/bin/env python3
"""
package_personal.py - a ready-to-run zip of the Rust client, launcher and server for the user's OWN second PC.

Unlike package_friend.py, it bundles the user's own 1.6.4 client.jar and sound assets, so the other PC needs no
Minecraft install. That makes it personal use only: never share, upload or commit the zip (it contains Mojang files).
The zip goes to dist/, which is gitignored.

Next to the zip, dist/suite-<version>-<commit8>/ holds the signed suite manifest and the content-addressed files (INST-1), and
dist/Minecraft-1.6.4-RS-Setup-<version>.exe is the offline installer with that suite inside (INST-4); the small web setup
dist/Minecraft-1.6.4-RS-WebSetup-<version>.exe is also left in the suite folder as setup.exe, which the Server Manager serves at /setup.exe.

RM-4 (docs/extensions/remote-manager/PLAN.md): the cross build also makes the static Linux x86-64 `mc_serve` (and `mc-agent` once its crate exists);
dist/server-linux-<version>-<commit8>.mcl is the signed server build for the agent and dist/mc-agent-<version> the one install file (the agent with that
bundle appended). The zip carries the one file as MC-RS/linux/mc-agent, so the suite manifest ships it and the Server Manager serves it at /mc-agent
(`curl http://<manager host>:25580/mc-agent -o mc-agent; chmod +x mc-agent; sudo ./mc-agent install` on the VPS).
RM-10: dist/linux-server-<version>/ holds the install file, the .mcl, docs/guides/LINUX-SERVER.md, its self-contained LINUX-SERVER.html
(make_linux_guide.py) and a README.txt; the zip (so the suite and both installers) carries the guide files in linux/ next to linux/mc-agent,
and the Server Manager's "Add Linux host... > How to install > Open the full guide" opens linux/LINUX-SERVER.html.

The zip is named mc164-rust-personal-v<version>-<commit8>.zip (version: VERSION at the repo root). After the zip is
written, its row is appended to docs/BUILDS.md and VERSION's PATCH is bumped (left in the working tree for the
coordinator to commit); --no-bump skips both (test builds).

The programs are built with cargo's dist profile (root Cargo.toml: release plus thin LTO and one codegen unit); tests,
preland and screens keep the release profile.

The build runs on the Linux GCP VM, never on the user's PC (user 2026-11-06: "my pc is for gpu tasks only"):
tools/scripts/cross_build.py cross-compiles the Windows programs there (x86_64-pc-windows-gnullvm, llvm-mingw, UCRT) and fetches them
to target/cross/<profile>/; this script runs it first (or, with --no-build, packs the last fetched build) and packs them. The
packing itself (zip, signing, installers) stays on the PC: it bundles the user's own files and keys. --local-build is the old
path (cargo on this machine, MSVC, target/<profile>): for machines that are not the user's PC.

Usage: python -I tools/scripts/package_personal.py [--no-build] [--no-bump] [--highlights "one line"] [--fast] [--vm civo]
                                                    [--local-build]
                                                    [--no-smoke] [--smoke-validation]

The programs that go into the zip are smoke-tested first (package_smoke.py, about 1-2 minutes on this PC's GPU, a window that never takes
focus): a new world on Vulkan for ~120 frames with the inventory opened and closed and a save, then mc_serve on 127.0.0.1 with a client
that joins and leaves. A crash, a panic, a crash report or the 2 minute budget fails the package (exit 4) before the zip is written and
before VERSION / docs/BUILDS.md change. --no-smoke skips it; --smoke-validation also turns the Vulkan validation layer on (needs the SDK).
"""
import argparse
import json
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import buildver  # noqa: E402
import backport_assets  # noqa: E402
import update_sign  # noqa: E402
import make_installer  # noqa: E402
import cross_build  # noqa: E402
import package_smoke  # noqa: E402
import make_studio_icon  # noqa: E402
import make_linux_guide  # noqa: E402
# the player builds use cargo's dist profile (root Cargo.toml [profile.dist]); --fast builds release (a much shorter
# build, programs a little slower); tests, preland and screens keep release
DIST_PROFILE = "dist"
RELEASE_PROFILE = "release"


def profile_for(fast):
    """The cargo profile of the player build: dist, or release with --fast."""
    return RELEASE_PROFILE if fast else DIST_PROFILE


def bin_dir(profile):
    """Where cargo puts the programs of a profile: target/<profile>."""
    return ROOT / "target" / profile
GAME = ROOT / "vendor-private" / "1.6.4"
SYS32 = Path("C:/Windows/System32")

PLAY_BAT = r"""@echo off
rem Starts the Rust 1.6.4 client. Multiplayer > Direct Connect > the host's address (e.g. 203.0.113.5:25565).
cd /d "%~dp0"
set /p NAME=Username (offline, any name):
if "%NAME%"=="" set NAME=Player
start "" mc-client.exe --jar "vendor-private\1.6.4\client.jar" --gameDir "game" --username "%NAME%" --user
"""

HOST_BAT = r"""@echo off
rem Hosts a Rust server (port 52047 by default: forward TCP 52047 on the router for internet play; change PORT below).
rem Console commands: stop, save-all, op <name>, whitelist add <name>, ... (vanilla 1.6.4 commands)
cd /d "%~dp0"
if not exist server mkdir server
set PORT=52047
mc_serve.exe --host 0.0.0.0 --port %PORT% --world "server\world" --files "server" --jar "vendor-private\1.6.4\client.jar"
pause
"""

README = """Minecraft 1.6.4 Rust port - personal test build (contains your own game files: do not share)

Join a server:   double-click play.bat, enter a name, then Multiplayer > Direct Connect > host:port
Host a server:   double-click host-server.bat (port 52047; Windows Firewall: allow mc_serve; for internet play forward
                 TCP 52047 on the router; whitelist: type "whitelist on" and "whitelist add NAME" in its console)
Launcher:        mc-launcher.exe - starts on the "Rust port" build (the Java builds are not in this package). It finds
                 mc-client.exe next to itself and the game files in vendor-private\\; its data goes to the "run" folder.
                 Settings has the checkbox "Performance layer (multithreaded; same game behaviour)", on by default;
                 off starts the client with MC_PERF_LAYER=0 (one thread, as the faithful core). For play.bat and
                 host-server.bat set MC_PERF_LAYER=0 yourself to turn the layer off.

Server manager:  mc-server-manager.exe - runs servers from profiles kept in the "servers" folder next to it (it starts
                 mc_serve.exe from the same folder): live console, server.properties editor, players, worlds with zip
                 backups, files, extensions; "Import server folder" copies an existing 1.6.4 server in. docs/HOSTING.md.

World Studio:    mc-world-studio.exe - edit world generation (biome rarity and size, ores, caves, decoration...) with a live
                 2D seed map and 3D preview. Your own worlds (singleplayer): turn on Options > Extensions > Gameplay >
                 World Generation; close the world; Singleplayer > Edit > "Enable custom world gen..." (makes a backup zip);
                 open the world folder (game\\saves\\<world>) in World Studio, change things, "Apply to this world", play.
                 New chunks use the new settings and blend into the land you already explored.
                 A server: in the server manager, World Gen page, switch World Generation on; stop the server; in World
                 Studio "Open world ..." the server's world folder (servers\\<profile>\\world), "Enable custom world gen",
                 change things, "Apply to this world"; start the server. While it runs, the World Gen page's "World Studio"
                 button opens the studio connected to it: Publish + Activate change new chunks live ("Activate previous" =
                 undo). Steps: docs\\extensions\\worldgen\\QUICKSTART.md in the source tree.

Flight recorder: if something odd happens (a freeze, a block that is not where it should be, a wrong colour, a crash), hold F3 and
                 press R while it is still on screen (or within half a minute). The chat says "Saved flight recorder: <file>"; the
                 file and a screenshot of that frame are in game\flight-recorder\ (also written by itself when the game crashes).
                 It holds the last 30 seconds: every tick, every packet, health changes, placements, sounds, frame times and the
                 entities drawn. Send the .txt (and .png) with your description. Off: MC_FLIGHT_RECORDER=0. The launcher's
                 Extensions page has the switch, the key, the seconds and a button for the folder.

Backports:       modern Minecraft features (launcher: Extensions > Backports, all on). Their textures and sounds are in
                 vendor-private\\backports\\ (fetched from Mojang by tools\\scripts\\backport_assets.py before the build).

Saves and options go to the "game" folder next to play.bat.
"""


def asset_problems(legacy, bp_out=None):
    """What is missing of the files the suite must carry: (problems, backport files). The suite's update DELETES whatever the new manifest lacks from
    every install that has it (update audit 2026-11-16, finding 2), so a package built on a PC without the backport files or the legacy sound folder
    must not be published: each problem is a reason to refuse."""
    problems = []
    n_legacy = sum(1 for f in Path(legacy).rglob("*") if f.is_file()) if Path(legacy).is_dir() else 0
    if n_legacy == 0:
        problems.append(f"no sound files under {legacy} (the update would delete them from every install)")
    bp_files, bp_warnings = backport_assets.packaged_files() if bp_out is None else backport_assets.packaged_files(bp_out)
    problems += [f"backport assets: {w}" for w in bp_warnings]
    return problems, bp_files


def build_cmd(cargo, profile):
    """The cargo command of the player build: every program the zip ships, with the shipped features, in that profile."""
    # (the packages and features are cross_build's: one list for the VM build and the local one)
    return [cargo, "build", "--profile", profile] + [x for p in cross_build.PACKAGES for x in ("-p", p)] + ["--features", ",".join(cross_build.FEATURES)]


def cross_problem(info, version, profile):
    """Why the fetched cross build is not the one to pack (None when it is): no build, another commit than HEAD, uncommitted
    work in it, or another VERSION (the programs bake it in)."""
    if info is None:
        return f"no build in {cross_build.out_dir(profile)}: run tools/scripts/cross_build.py (or drop --no-build)"
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    if info.get("head") != head:
        return f"built from {str(info.get('head'))[:8]}, HEAD is {head[:8]}"
    if info.get("dirty"):
        return "built from a tree with uncommitted changes"
    if info.get("version") != version:
        return f"built as VERSION {info.get('version')}, VERSION is {version}"
    return None


def linux_programs(cross, profile, version, linux_dir=None):
    """RM-4: (files, refusal) of the static Linux build the cross build fetched to target/cross/<profile>/linux: {"mc_serve": Path} and, once the
    mc-agent crate exists (RM-2: cross_build.linux_exes builds it then, nothing here changes), "mc-agent". `files` is empty, with a printed
    WARNING, when there is no such build (a local build, or a --no-build of a cross build from before RM-4); `refusal` is why a build that is there
    is not the one to pack (another commit than HEAD, uncommitted work, another VERSION), None when all is well."""
    d = Path(linux_dir) if linux_dir else cross_build.linux_out_dir(profile)
    if not cross:
        print("[personal] WARNING: --local-build has no Linux build: no mc-agent install file in this package")
        return {}, None
    p = d / "CROSS_BUILD.txt"
    info = json.loads(p.read_text()) if p.is_file() else None
    if info is None or not (d / "mc_serve").is_file():
        print(f"[personal] WARNING: no Linux build in {d} (cross_build.py builds it with the Windows programs): no mc-agent install file in this package")
        return {}, None
    problem = cross_problem(info, version, profile)
    if problem:
        return {}, f"the Linux build in {d}: {problem}"
    files = {n: d / n for n in cross_build.LINUX_EXES if (d / n).is_file()}
    return files, None


LINUX_GUIDE_MD = ROOT / "docs" / "guides" / "LINUX-SERVER.md"
LINUX_FOLDER = "linux-server-{version}"
# (5 lines, CRLF on disk: a Windows user opens it in Notepad)
LINUX_README = """Minecraft 1.6.4 RS - run your server on a Linux machine (build {version})
Open LINUX-SERVER.html in your web browser: it explains every step, from the Linux PC to your first world, and how to rent a server instead.
The install file for the VPS is {agent} (an x86-64 Linux machine or VPS: Ubuntu 22.04 / 24.04 or Debian 12; it does not run on Windows).
The Server Manager (Add Linux host... > How to install > Open the full guide) controls the server from this PC.
Personal use only, do not share.
"""


def linux_readme(version, agent_name):
    return LINUX_README.format(version=version, agent=agent_name).replace(chr(10), chr(13) + chr(10))


def linux_server_folder(dist, version, agent_file, bundle, guide_md=LINUX_GUIDE_MD):
    """RM-10: dist/linux-server-<version>/ = the one install file (mc-agent-<version>), the signed server build (.mcl), the guide LINUX-SERVER.md
    and its self-contained LINUX-SERVER.html, and a 5-line README.txt (open the html). Returns (folder, zip_files): `zip_files` is {archive name:
    Path, or bytes for a generated file} for the Windows zip (so the suite and both installers carry it): the guide, its html and a README under
    MC-RS/linux/ next to linux/mc-agent, which IS the install file (the one file already contains the .mcl: a second copy would only double the
    size). Returns (None, {}) without an install file or without the guide."""
    guide_md = Path(guide_md)
    if agent_file is None or not guide_md.is_file():
        return None, {}
    folder = Path(dist) / LINUX_FOLDER.format(version=version)
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    shutil.copy2(agent_file, folder / Path(agent_file).name)
    if bundle is not None:
        shutil.copy2(bundle, folder / Path(bundle).name)
    shutil.copy2(guide_md, folder / guide_md.name)
    guide_html = make_linux_guide.make(guide_md, folder / make_linux_guide.DST_NAME)
    (folder / "README.txt").write_bytes(linux_readme(version, Path(agent_file).name).encode("utf-8"))
    return folder, {"MC-RS/linux/LINUX-SERVER.md": folder / guide_md.name, "MC-RS/linux/LINUX-SERVER.html": guide_html,
                    "MC-RS/linux/README.txt": linux_readme(version, "mc-agent (in this folder)").encode("utf-8")}


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true", help="pack the programs of the last build (the last cross build fetched by cross_build.py)")
    ap.add_argument("--no-bump", action="store_true", help="test build: no docs/BUILDS.md row, VERSION stays")
    ap.add_argument("--highlights", default="", help="the docs/BUILDS.md highlights line for this build")
    ap.add_argument("--fast", action="store_true", help="release profile instead of dist (no thin LTO): a much shorter build")
    ap.add_argument("--local-build", action="store_true",
                    help="cargo on THIS machine (MSVC, target/<profile>) instead of the cross build on the VM: never on the user's PC")
    ap.add_argument("--no-pgo", action="store_true", help="cross build without the PGO profile (also what happens, with a warning, when the profile is missing or the VM's rustc differs from the one that merged it)")
    ap.add_argument("--allow-missing-assets", action="store_true",
                    help="package even when the backport files or the legacy sound folder are missing (the update then deletes them from every install: only for a throw-away build)")
    ap.add_argument("--no-smoke", action="store_true", help="skip the smoke test of the programs (package_smoke.py)")
    ap.add_argument("--smoke-validation", action="store_true", help="the smoke test runs the Vulkan validation layer too (needs the Vulkan SDK) and fails on errors")
    ap.add_argument("--vm", default=cross_build.remote.DEFAULT_VM, choices=sorted(cross_build.remote.VMS), help="the VM of the cross build")
    a = ap.parse_args(argv)
    version = buildver.read_version()
    profile = profile_for(a.fast)
    # (before the expensive build: a package that lacks files must not be published; the suite's update removes what the new manifest lacks)
    problems, bp_files = asset_problems(GAME / "assets" / "virtual" / "legacy")
    if problems and not a.allow_missing_assets:
        print("[personal] REFUSED: files the suite carries are missing; publishing would delete them from every install:", file=sys.stderr)
        for pr in problems:
            print(f"[personal]   {pr}", file=sys.stderr)
        print("[personal] fix them (tools/scripts/backport_assets.py) or pass --allow-missing-assets for a throw-away build", file=sys.stderr)
        return 2
    for pr in problems:
        print(f"[personal] WARNING (--allow-missing-assets): {pr}")
    # STUDIO-ICON: the World Studio's icon from the user's own crafting-table textures when .gib/icons has none; before the cross build
    # copies the icons to the VM. Without the textures it is a warning (make_studio_icon.ensure), never a failed package.
    make_studio_icon.ensure()
    cross = not a.local_build
    rel = cross_build.out_dir(profile) if cross else bin_dir(profile)
    if cross:
        if not a.no_build:
            rc, _ = cross_build.run(a.vm, fast=a.fast, pgo=None if a.no_pgo else "auto")
            if rc != 0:
                print("[personal] the cross build failed", file=sys.stderr)
                return rc
        problem = cross_problem(cross_build.read_info(profile), version, profile)
        if problem:
            print(f"[personal] cross build: {problem}", file=sys.stderr)
            if not a.no_bump:
                return 2
    elif not a.no_build:
        sys.path.insert(0, str(ROOT / "tools" / "scripts"))
        import testpar
        env = testpar.cargo_env()
        subprocess.run(build_cmd(testpar.cargo_exe(env), profile), cwd=ROOT, env=env, check=True)
    rev = subprocess.run(["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    out = ROOT / "dist" / buildver.zip_name("personal", version, rev)
    out.parent.mkdir(exist_ok=True)
    exes = {}
    for exe in ("mc-client.exe", "mc-launcher.exe", "mc_serve.exe", "mc-server-manager.exe", "mc-world-studio.exe"):
        # a newer copy from a side target dir wins (built there while the release exe was running / locked); the cross build has none
        alt = ROOT / "target" / "pkg" / profile / exe
        exes[exe] = alt if not cross and alt.is_file() and alt.stat().st_mtime > (rel / exe).stat().st_mtime else rel / exe
    if not a.no_smoke:
        # the exact programs of the zip run once before they are packed (nothing is written or bumped when they do not)
        print("[personal] smoke test of mc-client.exe and mc_serve.exe (package_smoke.py; --no-smoke skips) ...")
        problems = package_smoke.smoke(exes["mc-client.exe"], exes["mc_serve.exe"], GAME / "client.jar", ROOT / "run" / "package-smoke",
                                       validation=a.smoke_validation)
        if problems:
            print("[personal] SMOKE FAILED: nothing packed, VERSION unchanged (logs: run/package-smoke/)", file=sys.stderr)
            for pr in problems:
                print(f"[personal]   {pr}", file=sys.stderr)
            return 4
        print("[personal] smoke test OK")
    # (the MinGW build links no Visual C++ runtime: nothing to ship)
    dlls = {} if cross else {dll: SYS32 / dll for dll in ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll") if (SYS32 / dll).is_file()}
    # SRV-UPDATE: the signed client update (our own binaries and the runtime DLLs, never a Mojang file) is made first and goes INSIDE the zip, where
    # mc_serve of that install finds it by itself: installing the build on the server PC is all a host does
    update_files = {k: v for k, v in exes.items() if k in ("mc-client.exe", "mc-launcher.exe", "mc-world-studio.exe")}
    update_files.update(dlls)
    bundle, bundle_problem = update_sign.package_bundle(ROOT / "dist", version, rev, update_files, label="personal")
    # RM-4: the static Linux server build for the remote agent: dist/server-linux-<version>-<commit8>.mcl (signed, platform linux-x86_64) and the ONE
    # install file dist/mc-agent-<version> (the agent ELF + that .mcl); the file goes into the zip as linux/mc-agent, so the suite manifest carries it to
    # every install and the Server Manager's build host serves it at /mc-agent. Until crates/mc-agent exists (RM-2) the .mcl holds mc_serve alone and
    # there is no one-file (update_sign.package_linux says so).
    linux_files, linux_refusal = linux_programs(cross, profile, version)
    if linux_refusal:
        print(f"[personal] {linux_refusal}", file=sys.stderr)
        if not a.no_bump:
            return 2
        linux_files = {}
    linux_bundle, agent_file, linux_problem = update_sign.package_linux(ROOT / "dist", version, rev, linux_files, label="personal") if linux_files else (None, None, None)
    # RM-10: dist/linux-server-<version>/ (the install file, the .mcl, the guide as .md and .html, a README) and the guide files in the zip's linux/ folder
    linux_folder, linux_zip_files = linux_server_folder(ROOT / "dist", version, agent_file, linux_bundle)
    if linux_folder is not None:
        print(f"[personal] {linux_folder} (install file, server build, LINUX-SERVER.html)")
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        if agent_file is not None:
            z.write(agent_file, "MC-RS/linux/mc-agent")
        for arc, src in linux_zip_files.items():
            z.writestr(arc, src) if isinstance(src, bytes) else z.write(src, arc)
        for exe, src in exes.items():
            z.write(src, f"MC-RS/{exe}")
        for dll, src in dlls.items():
            z.write(src, f"MC-RS/{dll}")
        if bundle is not None:
            z.write(bundle, f"MC-RS/{update_sign.in_zip_name(version)}")
        # what the Rust port needs: the client jar (textures, models, lang), the version JSON (the launcher's root check)
        # and the sound assets; no Java builds (no libraries / natives / reference jars / JDK)
        z.write(GAME / "client.jar", "MC-RS/vendor-private/1.6.4/client.jar")
        z.write(GAME / "1.6.4.json", "MC-RS/vendor-private/1.6.4/1.6.4.json")
        legacy = GAME / "assets" / "virtual" / "legacy"
        for f in legacy.rglob("*"):
            if f.is_file():
                z.write(f, "MC-RS/vendor-private/1.6.4/assets/virtual/legacy/" + f.relative_to(legacy).as_posix())
        # the modern Mojang files of the backports (BP-0): exactly the files vendor-private/backports/extracted.json lists, each checked against its
        # recorded sha1 (tools/scripts/backport_assets.py fetches them); nothing else in that folder is packed. Without them the backports use their
        # vanilla fallbacks (tinted glass, the old chest sounds, silent witches).
        for f, arc in bp_files:
            z.write(f, "MC-RS/" + arc)
        print(f"[personal] backport assets: {max(len(bp_files) - 1, 0)} files")
        # VOX A5-8: the villager hats, faces and badges the user drew (vendor-private/textures/Villagers/, optional; the templates folder stays out)
        looks = sorted(f for f in (ROOT / "vendor-private" / "textures" / "Villagers").glob("*.png") if re.fullmatch(r"(hat|badge|face)_[A-Za-z0-9_-]+\.png", f.name))
        for f in looks:
            z.write(f, "MC-RS/vendor-private/backports/textures/entity/villager/vox/" + f.name)
        print(f"[personal] villager looks: {len(looks)} files")
        # the launcher's settings (run/launcher.json, missing fields take their defaults): start on the Rust build
        z.writestr("MC-RS/run/launcher.json", '{"build": "Rust", "perf_layer": true}\n')
        z.writestr("MC-RS/play.bat", PLAY_BAT.replace("\n", "\r\n"))
        z.writestr("MC-RS/host-server.bat", HOST_BAT.replace("\n", "\r\n"))
        title, rest = README.split("\n", 1)
        readme = f"{title}\nBuild: mc164 Rust port v{version} (commit {rev})\n{rest}"
        z.writestr("MC-RS/README.txt", readme.replace("\n", "\r\n"))
        z.writestr("MC-RS/VERSION", f"version {version}\ncommit {rev}\n")
    print(f"[personal] {out} ({out.stat().st_size // (1 << 20)} MB) - personal use only, do not share")
    # INST-4: the web setup is the mc-installer.exe (a newer copy from a side target dir wins, like the programs above); its hash goes into the SIGNED
    # suite manifest (update audit 2026-11-11: /setup.exe is served over plain http, so the host publishes only a setup the manifest names)
    setup_exe = rel / "mc-installer.exe"
    alt = ROOT / "target" / "pkg" / profile / "mc-installer.exe"
    if not cross and alt.is_file() and (not setup_exe.is_file() or alt.stat().st_mtime > setup_exe.stat().st_mtime):
        setup_exe = alt
    # INST-1: the same files as dist/suite-<version>-<commit8>/ (signed manifest.json + manifest.sig + files/<sha256>): what the Server Manager serves
    suite_dir, suite_problem = update_sign.package_suite(ROOT / "dist", out, version, rev, notes=a.highlights, label="personal", setup_exe=setup_exe)
    # INST-4: the offline installer (the setup exe + the suite folder) and the web setup
    installer_problem = None
    if suite_dir is not None:
        _, _, installer_problem = make_installer.package_installers(setup_exe, suite_dir, version, ROOT / "dist")
    if a.no_bump:
        print(f"[personal] --no-bump: VERSION and docs/BUILDS.md unchanged (v{version})")
    else:
        nxt = buildver.record_build(version, rev, "personal", a.highlights)
        print(f"[personal] recorded v{version} in docs/BUILDS.md (highlights: {a.highlights or '-'}); VERSION is now {nxt}")
        print("[personal] REMINDER for the coordinator: commit VERSION and docs/BUILDS.md (fill in the new row's highlights)")
    if bundle_problem or suite_problem or installer_problem or linux_problem:
        # the zip is made, but a build without its signed update would leave every player on it unable to update: fail loudly
        print(f"[personal] FAILED (the zip is written): {bundle_problem or suite_problem or installer_problem or linux_problem}", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
