"""
worktree.py - detached git worktrees outside the main checkout (default U:/mcwt, or $MCR_WT) for work that must not
see the main tree's uncommitted edits: verifying a commit (verify.py) and mutation testing (mutate.py).

Each worktree is reset to the given revision (`checkout -f`, `clean -fd`; ignored files such as `target` stay) and gets
junctions (Windows) or symlinks to the main tree's gitignored inputs (`LINKS`: goldens, game files, the decompiled
reference, the project-local toolchains).

  python -I tools/scripts/worktree.py link     in any worktree (e.g. an agent's): link those inputs from the main tree
                                               (oracle/golden is the SHARED dir; the worktree's own captures go to oracle/golden-overlay)

lock_worktree(start) / unlock_worktree(lock): a numbered worktree U:/mcwt/w<N> held by one process at a time
(mutate.py uses them, so two runs never reset or build in the same worktree).
"""
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


def main_root():
    """The main checkout (the parent of the common .git directory), also when run from a worktree."""
    common = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=ROOT, capture_output=True, text=True,
                            check=True).stdout.strip()
    return (ROOT / common).resolve().parent


WT = Path(os.environ.get("MCR_WT", "U:/mcwt" if os.name == "nt" else str(ROOT.parent / "mcwt")))
# gitignored inputs a worktree needs: goldens, game files, the decompiled reference, the project-local toolchains
LINKS = ("oracle/golden", "vendor-private", "reference", "tools/rust", "tools/jdk", "tools/bin")
# NOT a link: the worktree's own golden dir. oracle/golden is the shared (main checkout) dir; captures made here go to this
# overlay, reads look in it first, land.py promotes it (golden_paths.py, docs/ref/ORACLE.md). Gitignored, created on first capture.
GOLDEN_OVERLAY = "oracle/golden-overlay"


def pid_alive(pid):
    """Whether process `pid` runs (Windows: OpenProcess + GetExitCodeProcess == STILL_ACTIVE)."""
    if os.name == "nt":
        import ctypes
        k = ctypes.windll.kernel32
        h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            return False
        code = ctypes.c_ulong()
        ok = k.GetExitCodeProcess(h, ctypes.byref(code))
        k.CloseHandle(h)
        return bool(ok) and code.value == 259
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def lock_worktree(start):
    """Locks the first free numbered worktree U:/mcwt/w<N> with N >= start: an O_EXCL lock file w<N>.lock holding the
    pid. A lock whose pid is gone (or an empty one older than 10 s) is stale and taken over; a busy number is skipped.
    Returns (N, lock path); release with unlock_worktree."""
    WT.mkdir(parents=True, exist_ok=True)
    n = start
    while True:
        lock = WT / f"w{n}.lock"
        try:
            fd = os.open(str(lock), os.O_CREAT | os.O_EXCL | os.O_WRONLY)
        except FileExistsError:
            try:
                text = lock.read_text().strip()
                age = time.time() - lock.stat().st_mtime
            except OSError:
                continue  # released between the two calls: retry this number
            stale = (text.isdigit() and not pid_alive(int(text))) or (not text and age > 10)
            if stale:
                try:
                    lock.unlink()
                except OSError:
                    pass
                continue
            n += 1
            continue
        os.write(fd, str(os.getpid()).encode())
        os.close(fd)
        return n, lock


def unlock_worktree(lock):
    """Releases a lock taken by lock_worktree (only if it still holds this process's pid)."""
    try:
        if lock.read_text().strip() == str(os.getpid()):
            lock.unlink()
    except OSError:
        pass


def git(*args, cwd=ROOT, check=True):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=check)


def rev_parse(rev):
    return git("rev-parse", rev).stdout.strip()


def prepare(name, rev="HEAD", overlay=None):
    """The worktree `name` at `rev` (a commit id); returns its path. `overlay`: the golden overlay dir the tests in it must
    read first (the snapshot's own captures, see link_overlay), or None for the shared goldens only."""
    commit = rev_parse(rev)
    d = WT / name
    if not (d / ".git").exists():
        WT.mkdir(parents=True, exist_ok=True)
        if d.exists():
            shutil.rmtree(d)
        git("worktree", "prune")
        git("worktree", "add", "--detach", str(d), commit)
    else:
        git("checkout", "-q", "--detach", "-f", commit, cwd=d)
        git("clean", "-fdq", *[x for l in ("target", GOLDEN_OVERLAY) + LINKS for x in ("-e", l)], cwd=d)
    link_inputs(d)
    link_overlay(d, overlay)
    return d


def link_overlay(d, overlay):
    """Makes `<d>/oracle/golden-overlay` a link to `overlay` (another checkout's overlay dir, e.g. the snapshot whose branch
    is mutation-tested), so the tests in `d` read its unlanded captures first, exactly as the snapshot's own tests do. With
    overlay None (or a missing dir) an earlier link is removed; a real overlay dir with files is never replaced."""
    p = Path(d) / GOLDEN_OVERLAY
    if golden_paths.is_link(p):
        if overlay is not None and Path(overlay).is_dir() and p.resolve() == Path(overlay).resolve():
            return
        os.rmdir(p) if os.name == "nt" else os.unlink(p)
    elif p.exists():
        if any(p.iterdir()):
            raise SystemExit(f"[worktree] {p} holds golden captures (not a link); not replaced by {overlay}")
        p.rmdir()
    if overlay is None or not Path(overlay).is_dir():
        return
    p.parent.mkdir(parents=True, exist_ok=True)
    if os.name == "nt":
        subprocess.run(["cmd", "/c", "mklink", "/J", str(p), str(Path(overlay).resolve())], capture_output=True, check=True)
    else:
        p.symlink_to(Path(overlay).resolve(), target_is_directory=True)


def link_inputs(d):
    """Junctions / symlinks in worktree `d` to the main checkout's gitignored inputs."""
    main = main_root()
    if main.resolve() == Path(d).resolve():
        return
    for link in LINKS:
        p = Path(d) / link
        target = main / link
        if not target.exists() or p.exists():
            continue
        p.parent.mkdir(parents=True, exist_ok=True)
        if os.name == "nt":
            subprocess.run(["cmd", "/c", "mklink", "/J", str(p), str(target)], capture_output=True, check=True)
        else:
            p.symlink_to(target)


if __name__ == "__main__":
    import sys
    if sys.argv[1:] == ["link"]:
        link_inputs(ROOT)
        print(f"[worktree] {ROOT}: " + ", ".join(f"{l} -> {main_root() / l}" for l in LINKS))
        if main_root().resolve() != ROOT.resolve():
            print(f"[worktree] goldens: captures here go to {GOLDEN_OVERLAY}/ (yours alone; reads look there first, then in oracle/golden); "
                  "land.py promotes them into the shared dir")
    else:
        raise SystemExit(__doc__)
