"""Tests of make_linux_guide.py (RM-10: LINUX-SERVER.md -> the self-contained LINUX-SERVER.html):  python -I tools/scripts/test_make_linux_guide.py"""
import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_linux_guide as g  # noqa: E402


class Converter(unittest.TestCase):
    def test_the_blocks_the_guide_uses(self):
        md = "# Title\n\nHello `a<b` and **bold** and *it*.\n\n1. One:\n\n   ```\n   run this\n   ```\n2. Two\n   - sub\n\n| A | B |\n|---|---|\n| x \\| y | `z` |\n"
        h = g.render(md)
        self.assertIn("<h1", h)
        self.assertIn("<code>a&lt;b</code>", h)
        self.assertIn("<strong>bold</strong>", h)
        self.assertIn("<em>it</em>", h)
        self.assertIn("<pre><code>run this</code></pre>", h)
        self.assertIn("<ol><li>", h)
        self.assertIn("<ul><li>sub</li></ul>", h)
        self.assertIn("<td>x | y</td><td><code>z</code></td>", h)

    def test_comments_never_reach_the_html_and_do_not_split_a_list(self):
        md = "- a\n\n  <!-- TODO(coordinator): check this\n  over two lines -->\n- b <!-- TODO -->\n"
        h = g.render(md)
        self.assertNotIn("TODO", h)
        self.assertNotIn("<!--", h)
        self.assertEqual(h.count("<ul>"), 1, h)
        self.assertIn("<li>a</li><li>b</li>", h)

    def test_text_is_escaped(self):
        h = g.render("A <script>alert(1)</script> & more\n\n```\n<b>x</b>\n```\n")
        self.assertNotIn("<script>alert", h.split("<main>")[1])
        self.assertIn("&lt;b&gt;x&lt;/b&gt;", h)


class TheGuide(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.md = g.SRC.read_text(encoding="utf-8")
        cls.html = g.render(cls.md)

    def test_every_section_the_brief_names_is_there(self):
        heads = [re.sub(r"<[^>]+>", "", m) for m in re.findall(r"<h2[^>]*>(.*?)</h2>", self.html)]
        for want in ("What you need", "Connect to the Linux machine", "Copy the agent", "Open the ports", "Pair", "first server", "Everyday use", "Power", "over the internet", "Troubleshooting", "Security"):
            self.assertTrue(any(want.lower() in h.lower() for h in heads), (want, heads))

    def test_the_commands_come_from_the_agents_cli(self):
        for cmd in ("sudo ./mc-agent install", "mc-agent pair", "mc-agent status", "mc-agent unpair --all", "mc-agent uninstall --purge", "journalctl -u mc-agent -e",
                    "25590", "25565", "chmod +x"):
            self.assertIn(cmd, self.md, cmd)
        # the subcommands the guide uses all exist in cli.rs
        cli = (g.ROOT / "crates" / "mc-agent" / "src" / "cli.rs").read_text(encoding="utf-8")
        for sub in set(re.findall(r"mc-agent (install|pair|unpair|status|uninstall|run)\b", self.md)):
            self.assertIn(f"mc-agent {sub}", cli, sub)

    def test_the_home_network_rules_are_in_the_guide(self):
        # LAN first (user 2026-11-27): the router forwards the game port only, never the agent's; the internet switch and the power section exist
        for text in ("NEVER forward".lower(), "--allow-internet", "Pause When Empty", "Restore on AC power loss", "Wake-on-LAN", "25565", "Do not add any rule for 25590"):
            self.assertIn(text.lower(), self.md.lower(), text)

    def test_every_section_reference_points_at_a_section_that_exists(self):
        heads = [int(m) for m in re.findall(r"^## (\d+)\. ", self.md, flags=re.M)]
        self.assertEqual(heads, list(range(1, len(heads) + 1)))
        for n in re.findall(r"sections? (\d+)", self.md):
            self.assertIn(int(n), heads, n)

    def test_the_page_needs_nothing_from_the_internet_and_has_no_maintainer_notes(self):
        self.assertNotRegex(self.html, r'(src|href)="https?://')
        self.assertNotRegex(self.html, r"<link\b")
        self.assertNotIn("TODO", self.html)
        self.assertNotIn("<!--", self.html)
        self.assertIn("TODO(coordinator)", self.md)
        self.assertEqual(self.html.count("<script"), 1)
        # no Markdown left over in the text
        text = re.sub(r"<pre>.*?</pre>|<code>.*?</code>", "", self.html.split("<main>")[1], flags=re.S)
        self.assertNotIn("**", re.sub(r"<[^>]+>", "", text))

    def test_every_code_block_closes_and_every_table_row_has_the_head_width(self):
        self.assertEqual(self.md.count("```") % 2, 0)
        for t in re.findall(r"<table>.*?</table>", self.html, flags=re.S):
            width = t.count("<th>")
            for row in re.findall(r"<tr>(.*?)</tr>", t.split("<tbody>")[1], flags=re.S):
                self.assertEqual(row.count("<td>"), width, row[:80])


if __name__ == "__main__":
    unittest.main()
