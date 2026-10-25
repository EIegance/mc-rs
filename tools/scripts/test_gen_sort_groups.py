"""Tests for gen_sort_groups.py: the compiled-in table is the CSV, and the data check passes."""
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import gen_sort_groups  # noqa: E402


class GenSortGroups(unittest.TestCase):
    def test_generated_file_is_current(self):
        text = gen_sort_groups.generate()
        self.assertEqual(gen_sort_groups.OUT.read_text(encoding="utf8").replace("\r\n", "\n"), text)

    def test_row_count_and_groups(self):
        text = gen_sort_groups.generate()
        self.assertIn("pub static ROWS: [Row; 525]", text)
        self.assertIn("pub static GROUPS: [(&str, (i32, i32)); 23]", text)

    def test_check_script_passes(self):
        r = subprocess.run([sys.executable, "-I", str(HERE / "check_sort_groups.py")], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("SORT GROUPS OK", r.stdout)


if __name__ == "__main__":
    unittest.main()
