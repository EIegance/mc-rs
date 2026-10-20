"""Unit tests of np_triage.py (the allowlist parser, the classes, the generated NOT_PORTED.md and the --check):
python -I tools/scripts/test_np_triage.py"""
import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import np_triage as nt  # noqa: E402

A_RS = """pub fn f(x: u8) -> u8 {
    match x {
        0 => 1,
        _ => panic!("widget frobnication is not ported"),
    }
}
"""


def write(root, rel, text):
    p = os.path.join(root, *rel.split('/'))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, 'w', encoding='utf-8', newline='\n') as fh:
        fh.write(text)


def run(root, *args):
    """(exit code, stdout + stderr)."""
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
        code = nt.main(['--root', root, *args])
    return code, buf.getvalue()


class Allowlist(unittest.TestCase):
    def test_parses_entries_and_skips_comments(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'k.txt')
            write(d, 'k.txt', '# header\n\ncrates/mc-core/src/a.rs:widget frob | a reason | np1-x\n')
            entries = nt.load_kept(p)
            self.assertEqual(len(entries), 1)
            e = entries[0]
            self.assertEqual((e['path'], e['sub'], e['reason'], e['note'], e['line']),
                             ('crates/mc-core/src/a.rs', 'widget frob', 'a reason', 'np1-x', 3))

    def test_message_keeps_its_colons(self):
        with tempfile.TemporaryDirectory() as d:
            write(d, 'k.txt', 'crates/mc-core/src/a.rs:ClassCastException: an ench tag | r | n\n')
            self.assertEqual(nt.load_kept(os.path.join(d, 'k.txt'))[0]['sub'], 'ClassCastException: an ench tag')

    def test_malformed_lines_are_refused(self):
        bad = ['crates/mc-core/src/a.rs:msg | only two', 'crates/mc-core/src/a.rs | no colon | n',
               'crates/mc-core/src/a.txt:msg | r | n', 'crates/mc-core/src/a.rs: | r | n',
               'crates/mc-core/src/a.rs:msg |  | n']
        for line in bad:
            with self.subTest(line=line), tempfile.TemporaryDirectory() as d:
                write(d, 'k.txt', line + '\n')
                with self.assertRaises(ValueError):
                    nt.load_kept(os.path.join(d, 'k.txt'))

    def test_match_needs_same_file_and_a_substring(self):
        kept = [dict(path='crates/mc-core/src/a.rs', sub='widget', reason='r', note='n', line=1)]
        self.assertIsNotNone(nt.kept_entry(kept, 'crates/mc-core/src/a.rs', 'a widget frob is not ported'))
        self.assertIsNone(nt.kept_entry(kept, 'crates/mc-core/src/b.rs', 'a widget frob is not ported'))
        self.assertIsNone(nt.kept_entry(kept, 'crates/mc-core/src/a.rs', 'a gadget is not ported'))


class Markdown(unittest.TestCase):
    def test_pipes_survive_the_table_round_trip(self):
        site = dict(site='crates/mc-core/src/a.rs:3', path='crates/mc-core/src/a.rs', line=3, kind='arm', area='core/a',
                    batch='B0', effort='S1', msg='x | y is not ported', vanilla='', fn='f', class_=nt.OPEN_CLASS,
                    reason='', note='', overrides='')
        text = nt.write_not_ported([site], '.')
        rows = nt.parse_not_ported(text)
        self.assertEqual(rows, [('crates/mc-core/src/a.rs', 'x | y is not ported', 'open')])

    def test_kept_rows_round_trip_with_their_reason(self):
        site = dict(site='crates/mc-core/src/a.rs:3', path='crates/mc-core/src/a.rs', line=3, kind='arm', area='core/a',
                    batch='B0', effort='D', msg='widget frobnication is not ported', vanilla='', fn='f',
                    class_=nt.KEPT_CLASS, reason='unreachable', note='np1-x', overrides='')
        text = nt.write_not_ported([site], '.')
        self.assertEqual(nt.parse_not_ported(text), [('crates/mc-core/src/a.rs', 'widget frobnication is not ported', 'kept')])
        self.assertIn('Counts: 1 game-path sites, 0 open, 1 D (kept).', text)


class Check(unittest.TestCase):
    def test_lifecycle_of_a_site(self):
        with tempfile.TemporaryDirectory() as root:
            write(root, 'crates/mc-core/src/a.rs', A_RS)
            write(root, 'tools/scripts/np_kept.txt', '# none yet\n')
            # 1. no NOT_PORTED.md yet: the check refuses
            code, out = run(root, '--check')
            self.assertEqual(code, 1)
            self.assertIn('missing', out)
            # 2. generated, then clean
            self.assertEqual(run(root, '--write-not-ported')[0], 0)
            code, out = run(root, '--check')
            self.assertEqual(code, 0, out)
            self.assertIn('np-triage check OK', out)
            # 3. lines move above the site: still listed (file and message, not line numbers)
            write(root, 'crates/mc-core/src/a.rs', '\n\n\n' + A_RS)
            self.assertEqual(run(root, '--check')[0], 0)
            # 4. a new panic slips in unlisted: refused, and named
            write(root, 'crates/mc-core/src/b.rs',
                  'pub fn g() { panic!("gadget spin is not ported"); }\n')
            code, out = run(root, '--check')
            self.assertEqual(code, 1)
            self.assertIn('crates/mc-core/src/b.rs:1', out)
            # 5. kept by the allowlist: passes
            write(root, 'tools/scripts/np_kept.txt',
                  '# none yet\ncrates/mc-core/src/b.rs:gadget spin | a test reason | test-note\n')
            self.assertEqual(run(root, '--check')[0], 0)
            # 6. the list is regenerated after the change: the kept site is listed as D (kept)
            self.assertEqual(run(root, '--write-not-ported')[0], 0)
            self.assertEqual(run(root, '--check')[0], 0)
            # 7. the widget panic is ported away: its row is stale, the check says so
            write(root, 'crates/mc-core/src/a.rs', 'pub fn f(x: u8) -> u8 { x }\n')
            code, out = run(root, '--check')
            self.assertEqual(code, 1)
            self.assertIn('widget frobnication', out)
            # 8. and an allowlist entry that matches nothing is stale too
            self.assertEqual(run(root, '--write-not-ported')[0], 0)
            write(root, 'tools/scripts/np_kept.txt',
                  '# none yet\ncrates/mc-core/src/b.rs:gadget spin | a test reason | test-note\n'
                  'crates/mc-core/src/b.rs:gone for good | a test reason | test-note\n')
            code, out = run(root, '--check')
            self.assertEqual(code, 1)
            self.assertIn('matches no site', out)

    def test_malformed_allowlist_fails_the_check(self):
        with tempfile.TemporaryDirectory() as root:
            write(root, 'crates/mc-core/src/a.rs', A_RS)
            write(root, 'tools/scripts/np_kept.txt', 'crates/mc-core/src/a.rs:widget frob | no note\n')
            code, out = run(root, '--check')
            self.assertEqual(code, 1)
            self.assertIn('np_kept.txt:1', out)

    def test_diagnostic_and_harness_sites_are_not_counted(self):
        with tempfile.TemporaryDirectory() as root:
            write(root, 'crates/mc-core/tests/t.rs', 'fn t() { panic!("harness thing is not ported"); }\n')
            write(root, 'tools/scripts/np_kept.txt', '# none\n')
            self.assertEqual(run(root, '--write-not-ported')[0], 0)
            code, out = run(root, '--check')
            self.assertEqual(code, 0, out)
            self.assertIn('0 game-path sites', out)


if __name__ == '__main__':
    unittest.main()
