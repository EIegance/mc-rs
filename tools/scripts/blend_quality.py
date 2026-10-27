"""blend_quality.py - run the chunk blending quality harness (world gen project, WG-C4) and print its summary.

  python -I tools/scripts/blend_quality.py                      full matrix (3 seeds x 7 configs x 4 frontier shapes = 84 cases, ~75 s)
  python -I tools/scripts/blend_quality.py --quick              1 seed, the 2 extreme configs, edge + island (4 cases, ~5 s)
  python -I tools/scripts/blend_quality.py --check              exit 1 when a case breaks the thresholds (harness.rs THRESHOLDS)
  python -I tools/scripts/blend_quality.py --out DIR --seeds 0,2 --configs sea+30,wild-caves --shapes edge,ragged --no-png --serial

Wraps `cargo run --release -p mc-core --example blend_quality -- ...` (all arguments pass through). Output (default
U:/mcwt/reports/blend-quality): report.md (worst cases, summary table, one metric table per case), <case>.png (isometric seam
area, old chunks brighter, frontier red) and <case>_top.png (top-down: height without blending | with blending | biomes).
The same thresholds run as a test: `cargo test -p mc-core --release --test blend_quality`.
"""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def main(argv):
    cmd = ["cargo", "run", "--release", "-p", "mc-core", "--example", "blend_quality", "--", *argv]
    return subprocess.run(cmd, cwd=ROOT).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
