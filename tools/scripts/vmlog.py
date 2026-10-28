"""Prints lines of a testpar log on the Oracle VM that match a regex, cut to a width.

python -I tools/scripts/vmlog.py <test-name-fragment> <regex> [width]
  e.g. python -I tools/scripts/vmlog.py oracle_nbtfuzz "GAP|nbtfuzz:" 240
The log is the newest ~/mcwt/target-s-<this worktree>/testpar/release/*<fragment>*.log.
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import remote  # noqa: E402

frag, rx = sys.argv[1], sys.argv[2]
width = int(sys.argv[3]) if len(sys.argv) > 3 else 240
agent = os.path.basename(os.getcwd()).replace("agent-", "agent-")
cmd = f"ls -t ~/mcwt/target-s-{agent}/testpar/release/*{frag}*.log | head -1 | xargs cat"
rc, out, err = remote.ssh(remote.DEFAULT_VM, cmd, check=False)
text = out.decode("utf-8", errors="replace")
for line in text.splitlines():
    for m in re.finditer("(?:" + rx + ").*", line):
        sys.stdout.buffer.write((m.group(0)[:width] + "\n").encode("utf-8", errors="replace"))
        break
