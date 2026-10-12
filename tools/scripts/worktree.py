"""
worktree.py - detached git worktrees outside the main checkout (default U:/mcwt, or $MCR_WT) for work that must not
see the main tree's uncommitted edits: verifying a commit (verify.py) and mutation testing (mutate.py).

Each worktree is reset to the given revision (`checkout -f`, `clean -fd`; ignored files such as `target` stay) and gets
junctions (Windows) or symlinks to the main tree's gitignored inputs (`LINKS`: goldens, game files, the decompiled
reference, the project-local toolchains).

  python -I tools/scripts/worktree.py link     in any worktree (e.g. an agent's): link those inputs from the main tree
"""
import os
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def main_root():
    """The main checkout (the parent of the common .git directory), also when run from a worktree."""
    common = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=ROOT, capture_output=True, text=True,
                            check=True).stdout.strip()
    return (ROOT / common).resolve().parent


WT = Path(os.environ.get("MCR_WT", "U:/mcwt" if os.name == "nt" else str(ROOT.parent / "mcwt")))
# gitignored inputs a worktree needs: goldens, game files, the decompiled reference, the project-local toolchains
LINKS = ("oracle/golden", "vendor-private", "reference", "tools/rust", "tools/jdk", "tools/bin")


def git(*args, cwd=ROOT, check=True):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=check)


def rev_parse(rev):
    return git("rev-parse", rev).stdout.strip()


def prepare(name, rev="HEAD"):
    """The worktree `name` at `rev` (a commit id); returns its path."""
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
        git("clean", "-fdq", *[x for l in ("target",) + LINKS for x in ("-e", l)], cwd=d)
    link_inputs(d)
    return d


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
    else:
        raise SystemExit(__doc__)
