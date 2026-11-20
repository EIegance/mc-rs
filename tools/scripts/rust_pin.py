#!/usr/bin/env python3
"""The one Rust version of this project (the VMs, the cross builds and the PC all use it).

The pin lives in the repo's `rust-toolchain.toml` (`channel = "1.99.1"`): rustup honours that file for every cargo / rustc
run inside the repo, so testpar, clippy, the cross builds and the VM jobs compile with the same compiler and clippy.
cloud_setup.sh reads the same file (it never installs `stable`), `remote.py status` checks each VM against it.

To move to a newer Rust: edit `rust-toolchain.toml` only, run `tools/scripts/cloud_setup.sh` on each VM, then `remote.py status`.

  python -I tools/scripts/rust_pin.py          prints the pinned version
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLCHAIN_FILE = ROOT / "rust-toolchain.toml"
_CHANNEL_RE = re.compile(r'^\s*channel\s*=\s*"([^"]+)"\s*(?:#.*)?$', re.M)
_RUSTC_RE = re.compile(r"\brustc\s+(\d+\.\d+\.\d+(?:-[A-Za-z0-9.]+)?)\b")


def pinned_version(path=TOOLCHAIN_FILE):
    """The `channel` of rust-toolchain.toml: an exact version such as "1.99.1". Anything else (stable, nightly, a
    missing file, no channel) is an error: the pin must name one version."""
    text = Path(path).read_text(encoding="utf-8")
    m = _CHANNEL_RE.search(text)
    if not m:
        raise ValueError(f"{path}: no channel = \"...\" line")
    ver = m.group(1)
    if not re.fullmatch(r"\d+\.\d+\.\d+", ver):
        raise ValueError(f"{path}: channel {ver!r} is not an exact version (1.99.1 style): the pin must not float")
    return ver


def rustc_version(text):
    """The version of a `rustc --version` / `rustc -V` line ("rustc 1.99.1 (abc 2026-..)" -> "1.99.1"), or None."""
    m = _RUSTC_RE.search(text or "")
    return m.group(1) if m else None


def check_line(vm, text, pin):
    """One status line for a VM: the rustc it reports and whether it matches the pin. `text` is the VM's
    `rustc -V` output, or empty / None when the VM did not answer."""
    found = rustc_version(text)
    if found is None:
        return f"rust: {vm}: WARNING: no rustc answer (pin {pin}); run tools/scripts/cloud_setup.sh on it"
    if found != pin:
        return f"rust: {vm}: WARNING: rustc {found} != pin {pin} (run tools/scripts/cloud_setup.sh on {vm})"
    return f"rust: {vm}: rustc {found} (pin {pin}) OK"


if __name__ == "__main__":
    try:
        print(pinned_version())
    except (OSError, ValueError) as e:
        print(f"rust_pin: {e}", file=sys.stderr)
        sys.exit(1)
