#!/usr/bin/env python
"""Not-ported sites: triage report, generated docs/NOT_PORTED.md, and the check (NP0 / NP-end).

Scans crates/**/*.rs for every panic / assert / expect whose message says "not ported" (and every `todo!` /
`unimplemented!`; comments excluded). Each game-path site gets a class:
  D (kept)  its file and message substring are listed in tools/scripts/np_kept.txt: the panic stays on purpose
            (unreachable from play, or vanilla throws too), with the reason and the note that proved it
  open      a game-path site not in the allowlist: still to clear, or still to classify
  not game  a harness site (crates/*/tests, T) or client / diagnostic text (X): not counted

Modes:
  python -I tools/scripts/np_triage.py [--csv] [-o FILE]   the triage report (docs/reports/np-triage.md is the copy)
  python -I tools/scripts/np_triage.py --write-not-ported  regenerate docs/NOT_PORTED.md (counts, open sites, kept sites)
  python -I tools/scripts/np_triage.py --check             exit 1 when a game-path site is neither kept nor listed in
                                                           docs/NOT_PORTED.md, or a listed row / allowlist entry no longer
                                                           matches the source. Matches file + message, never line numbers.
                                                           verify.py runs it on the snapshot (no VM needed).

Columns of the report: site (file:line), kind (arm = a `_ =>` / `other =>` match arm, guard = assert!/if-guard, else =
let-else, expect, diag = a message that is only shown, not a panic), class, area, batch, effort, message, vanilla names,
enclosing Rust fn.

Effort (a GUESS from the message and the shape of the site; refine in the first ten minutes of the batch):
  S0  mechanical: one arm, vanilla runs the base-class behaviour or a one-line table entry; Haiku can do it
  S1  small: one vanilla method per arm, a few branches / random draws; Sonnet
  M   medium or more: ordering across ticks, new entity state, identity-hash order, a new subsystem
  D   defensive: unreachable in play (an entity that left the world, a malformed tag where vanilla itself throws,
      an index that vanilla crashes on); keep the panic, no work
  T   test or probe harness (crates/*/tests), not game behaviour
  X   not a game path (client UI, render, diagnostics text)
"""
import argparse
import collections
import csv
import io
import os
import re
import sys

KEPT_CLASS = 'D (kept)'
OPEN_CLASS = 'open'
NOT_GAME_CLASS = 'not game'
KEPT_LIST = 'tools/scripts/np_kept.txt'  # repo-relative, slash-separated (shown in messages)
NOT_PORTED_MD = 'docs/NOT_PORTED.md'
DEFAULT_ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..')

PAT = re.compile(r'not ported|not_ported!|unimplemented!\s*\(|todo!\s*\(')
STR = re.compile(r'"((?:[^"\\]|\\.)*)"')
FN = re.compile(r'^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:const\s+)?(?:unsafe\s+)?fn\s+([A-Za-z0-9_]+)')
CLASS_METHOD = re.compile(r'\b([A-Z][A-Za-z]+)\.([a-z][A-Za-z]+)\b')
CAMEL = re.compile(r'\b([a-z]+[A-Z][A-Za-z]*)\b')
RUST_WORDS = {'hasEffect', 'isEmpty'}

# (regex on "path | message", batch id, effort). First match wins. Order matters.
RULES = [
    (r'^crates/[^|]*/tests/', 'T1 test harness', 'T'),
    (r'^crates/(client|render-vk)/', 'C1 client UI and render', 'X'),
    # --- defensive: unreachable in play, or vanilla itself throws on it ---
    (r'ClassCastException|ArrayIndexOutOfBounds|NullPointerException|tag of another type|that is not a (list|string|compound)|'
     r'no compound|no string|unpaired surrogate|without a UUID|does not read back|could not be added|unknown criterion|'
     r'unknown objective|score of an unknown', 'D1 vanilla throws / malformed data', 'D'),
    (r'left the world|that left|is gone|gone but|never in the world|never a player|out of the entity map|was never|'
     r'not in the world|unloaded chunk|removes its own|killed by an attacker that left', 'D2 entity gone (defensive)', 'D'),
    (r'WeightedPicker|offers with an unregistered item', 'D1 vanilla throws / malformed data', 'D'),
    (r'while (block|the global) entities tick', 'B6 dragon / lightning / piston / explosion edge cases', 'M'),
    (r'button click in a menu|over an open menu', 'B11 menu and packet guards', 'S0'),
    (r'attack damage modifier of operation|enchanted flint', 'B7 enchant / potion / map data', 'S1'),
    (r'step sounds|onSteppedOn|block callbacks not ported', 'B3 block arms (tick / neighbour / use / drops / collision)', 'S1'),
    (r'death message of damage source|fall location', 'B1 damage matrix (X hurts kind Y)', 'S1'),
    (r'pig ridden by', 'B4 item / packet / vehicle arms', 'S1'),
    # --- A: damage / attack matrix (who hurts what) ---
    (r'hurting|attacking|striking|damage to|hurt by|attacker of that kind|thorns damage|look vector|shooter is|'
     r'witch attacking|findTarget|probe projectile|magic damage|a wither hurt', 'B1 damage matrix (X hurts kind Y)', 'S1'),
    # --- B: entity-kind tables (spawn / population / init / spawner) ---
    (r'natural spawning|population of|initializing a|spawner of|creature spawn entries|'
     r'spawner entry|spider jockey|skeleton (changing|turning)', 'B2 kind tables (spawn / population / init)', 'S0'),
    # --- C: block arms ---
    (r'neighborChanged|collision box of block|tick of block|Block\.doEvent|use of block|canSurvive|canBePlaced|dropItems|ray tracing through block|'
     r'signal of block|jukebox analog|block entity of block|block callbacks|tripwire|pressed|weighted plate|'
     r'water evaporating|falling block|(brewing stand|hopper|beacon|command block|enchanting table|\{\}) over|'
     r'over \{other', 'B3 block arms (tick / neighbour / use / drops / collision)', 'S0'),
    # --- D: item, packet and vehicle arms ---
    (r'using item|placing item|minecart item|minecart variant|handling packet|the command \{other\}|is not ported in this build|'
     r'riding |a minecart meeting|a boat meeting|rider|mob rider', 'B4 item / packet / vehicle arms', 'S1'),
    # --- E: dimension changes ---
    (r'changing dimension|end portal|nether portal|touching fire|dimension|portal|sleeping outside', 'B5 dimension and portals', 'M'),
    # --- F: dragon / lightning / piston / explosion states ---
    (r'ender dragon|dragon part|lightning|piston|explosion|tree bins|identity-hash', 'B6 dragon / lightning / piston / explosion edge cases', 'M'),
    # --- G: potion / enchant / map / book data ---
    (r'enchantment \{id\}|potion|CustomPotion|status effect|map (of|over|with)|a map|book|StoredEnchantments|scoreboard',
     'B7 enchant / potion / map data', 'S1'),
    # --- H: AI states ---
    (r'bodyMovement|movement control|look control|fleeing|jump boost|leash|bred foal|horse|pig ride|thrown off|goals run|hay',
     'B8 mob AI states', 'M'),
    (r'throwable|ender pearl|arrow|thorns|bobber|releasing an item|hooked', 'B9 projectile edge cases', 'S1'),
    (r'command|spreadplayers|publish|text|world type|Anvil format|level-type|respawn|second login|dead player', 'B10 server and commands', 'S1'),
]
RULES = [(re.compile(p, re.I), b, e) for p, b, e in RULES]

TABLE = {
    'mining': 'blocks', 'block_logic': 'blocks', 'drops': 'blocks', 'liquid': 'blocks', 'random_ticks': 'blocks',
    'reinforce': 'blocks', 'tools': 'blocks', 'world': 'blocks', 'block_entities': 'blocks', 'beds': 'blocks',
    'items': 'blocks', 'chunk': 'blocks', 'entities': 'entities', 'pistons': 'redstone', 'redstone': 'redstone',
    'redstone_io': 'redstone', 'dispense': 'redstone', 'hoppers': 'redstone', 'combat': 'combat', 'golems': 'combat',
    'wither': 'combat', 'lightning': 'combat', 'hazards': 'combat', 'sb': 'combat', 'explosion': 'combat',
    'nether_mobs': 'mobs', 'ocelot': 'mobs', 'witch': 'mobs', 'old_ai': 'mobs', 'monsters': 'mobs', 'mobs': 'mobs',
    'horses': 'mobs', 'horse_ride': 'mobs', 'pig_ride': 'mobs', 'leash': 'mobs', 'silverfish': 'mobs',
    'client_mobs': 'mobs', 'spawner': 'spawning', 'mob_spawner': 'spawning', 'populate': 'spawning',
    'vehicles': 'vehicles', 'boats': 'vehicles', 'dragon': 'end', 'dimension': 'dimension', 'projectiles': 'projectiles',
    'fishing': 'projectiles', 'potions': 'items', 'potion': 'items', 'enchant': 'items', 'anvil': 'items',
    'protection': 'items', 'maps': 'items', 'trade': 'items', 'menu': 'items', 'scoreboard': 'items', 'entity_nbt': 'items',
}


def area_of(path):
    p = path.replace('\\', '/')
    parts = p.split('/')
    name = os.path.basename(p)[:-3]
    if '/tests/' in p:
        return 'harness'
    if parts[1] == 'client':
        return 'client'
    if parts[1] == 'render-vk':
        return 'render'
    if parts[1] == 'mc-server':
        return 'server/' + ('commands' if 'commands' in p else name)
    return TABLE.get(name, 'core/' + name)


def message_of(lines, i):
    """The string literal of the site: on the line, else on the next 3 lines; prefers one that says not ported."""
    best = None
    for j in range(i, min(i + 4, len(lines))):
        for m in STR.finditer(lines[j]):
            if 'not ported' in m.group(1):
                return m.group(1)
            if best is None:
                best = m.group(1)
        if best is not None and j > i:
            break
    return best or lines[i].strip()


def kind_of(lines, i):
    ctx = ' '.join(l.strip() for l in lines[max(0, i - 2):i + 1])
    cur = lines[i].strip()
    if re.search(r'=>\s*(\{\s*)?(panic!|unimplemented!|todo!)', ctx) or re.match(r'(other|_|[a-z]+)\s*(if .*)?=>', cur):
        return 'arm'
    if re.search(r'\bassert(_eq)?!\(', cur):
        return 'guard'
    if 'else {' in ctx and 'panic!' in ctx:
        return 'else'
    if '.expect(' in ctx:
        return 'expect'
    if 'panic!' in ctx:
        return 'guard'
    back = ' '.join(l.strip() for l in lines[max(0, i - 4):i + 1])  # a multi-line assert!( / expect( / panic!(
    if re.search(r'assert(_eq)?!\($', ' '.join(l.strip() for l in lines[max(0, i - 4):i])) or re.search(r'assert(_eq)?!\(\s*$', back) \
            or re.search(r'assert!\(\s*[^;]*,\s*"', back):
        return 'guard'
    if re.search(r'panic!\(\s*$', ' '.join(l.strip() for l in lines[max(0, i - 3):i])) or '.expect(' in back:
        return 'guard'
    return 'diag'


def vanilla_names(msg):
    names = ['%s.%s' % cm for cm in CLASS_METHOD.findall(msg)]
    for w in CAMEL.findall(msg):
        if w not in RUST_WORDS and w not in names:
            names.append(w)
    return names[:3]


def enclosing_fn(lines, i):
    for j in range(i, max(-1, i - 400), -1):
        m = FN.match(lines[j])
        if m:
            return m.group(1)
    return ''


def classify(key, kind):
    if kind == 'diag':
        if key.startswith('crates/mc-server/src/') and 'tests/' not in key:
            return 'F1 whole features (not a single site)', 'M'
        return 'X1 diagnostic text', 'X'
    for pat, batch, eff in RULES:
        if pat.search(key):
            return batch, eff
    return 'B0 unsorted', 'S1'


def refine_effort(batch, eff, kind, msg):
    if eff in ('D', 'T', 'X'):
        return eff
    if kind == 'guard' and eff == 'S0':
        return 'S1'  # an assert on a state is more than one arm
    return eff


def load_kept(path):
    """The allowlist: 'file:message substring | reason | note' per line; '#' comments and blank lines are skipped.
    Raises ValueError (with file and line) on a malformed line."""
    entries = []
    if not os.path.exists(path):
        raise ValueError('%s: missing' % path)
    with open(path, encoding='utf-8') as fh:
        for n, raw in enumerate(fh, 1):
            line = raw.strip()
            if not line or line.startswith('#'):
                continue
            parts = [p.strip() for p in line.split(' | ')]
            if len(parts) != 3 or not all(parts):
                raise ValueError('%s:%d: want "file:message substring | reason | note"' % (path, n))
            head, reason, note = parts
            rel, sep, sub = head.partition(':')
            sub = sub.strip()
            if not sep or not rel.endswith('.rs') or not sub:
                raise ValueError('%s:%d: want "crates/<...>.rs:<message substring>" before the first " | "' % (path, n))
            entries.append(dict(path=rel.replace('\\', '/'), sub=sub, reason=reason, note=note, line=n))
    return entries


def kept_entry(kept, rel, msg):
    for e in kept:
        if e['path'] == rel and e['sub'] in msg:
            return e
    return None


def scan(root, kept):
    """Every not-ported site under crates/. Returns (sites, matched): matched = the allowlist line numbers that
    matched at least one game-path site."""
    sites = []
    matched = set()
    for dp, dn, fn in os.walk(os.path.join(root, 'crates')):
        dn[:] = [d for d in dn if not d.startswith('target')]
        for f in fn:
            if not f.endswith('.rs'):
                continue
            full = os.path.join(dp, f)
            rel = os.path.relpath(full, root).replace('\\', '/')
            with open(full, encoding='utf-8', errors='replace') as fh:
                lines = fh.read().split('\n')
            in_tests = False
            for i, line in enumerate(lines):
                if re.match(r'#\[cfg\(test\)\]', line):
                    in_tests = True
                if not PAT.search(line) or line.lstrip().startswith('//'):
                    continue
                code = line.split('//', 1)[0]
                if not PAT.search(code):
                    continue  # only in a trailing comment
                msg = message_of(lines, i)
                kind = kind_of(lines, i)
                key_path = rel
                if in_tests and '/tests/' not in rel:
                    key_path = rel[:rel.rfind('/') + 1] + 'tests/' + os.path.basename(rel)  # unit-test module in src
                batch, eff = classify(key_path + ' | ' + msg, kind)
                eff = refine_effort(batch, eff, kind, msg)
                site = dict(site='%s:%d' % (rel, i + 1), path=rel, line=i + 1, kind=kind, area=area_of(key_path),
                            batch=batch, effort=eff, msg=msg, vanilla=', '.join(vanilla_names(msg)),
                            fn=enclosing_fn(lines, i), class_=NOT_GAME_CLASS, reason='', note='')
                if eff not in ('T', 'X'):
                    e = kept_entry(kept, rel, msg)
                    if e is not None:
                        site.update(class_=KEPT_CLASS, reason=e['reason'], note=e['note'])
                        matched.add(e['line'])
                    else:
                        site['class_'] = OPEN_CLASS
                sites.append(site)
    sites.sort(key=lambda s: (s['path'], s['line']))
    return sites, matched


def vanilla_override_count(root, name):
    """How many Block classes of the reference define a method of that name (a sizing hint for block arms)."""
    meth = name.split('.')[-1]
    d = os.path.join(root, 'reference', 'src', 'client', 'net', 'minecraft', 'block')
    if not os.path.isdir(d):
        return None
    rx = re.compile(r'\b(public|protected)\s+[\w<>\[\]]+\s+' + re.escape(meth) + r'\s*\(')
    n = 0
    for f in os.listdir(d):
        if f.endswith('.java') and f != 'Block.java':
            try:
                with open(os.path.join(d, f), encoding='utf-8', errors='replace') as fh:
                    if rx.search(fh.read()):
                        n += 1
            except OSError:
                pass
    return n


def esc(t):
    """A markdown table cell: pipes escaped (the message itself is kept verbatim otherwise)."""
    return t.replace('|', '\\|')


def unesc_cells(line):
    """The cells of a markdown table row written by this script (pipes inside a cell are escaped as \\|)."""
    cells = re.split(r'(?<!\\)\|', line.strip())[1:-1]
    return [c.strip().replace('\\|', '|') for c in cells]


def vanilla_override_count(root, name):
    """How many Block classes of the reference define a method of that name (a sizing hint for block arms)."""
    meth = name.split('.')[-1]
    d = os.path.join(root, 'reference', 'src', 'client', 'net', 'minecraft', 'block')
    if not os.path.isdir(d):
        return None
    rx = re.compile(r'\b(public|protected)\s+[\w<>\[\]]+\s+' + re.escape(meth) + r'\s*\(')
    n = 0
    for f in os.listdir(d):
        if f.endswith('.java') and f != 'Block.java':
            try:
                with open(os.path.join(d, f), encoding='utf-8', errors='replace') as fh:
                    if rx.search(fh.read()):
                        n += 1
            except OSError:
                pass
    return n


def add_overrides(root, sites):
    cache = {}
    for s in sites:
        s['overrides'] = ''
        if s['batch'].startswith('B3') and s['vanilla']:
            n = s['vanilla'].split(',')[0].strip()
            if n not in cache:
                cache[n] = vanilla_override_count(root, n)
            if cache[n] is not None:
                s['overrides'] = '%s: %d Block classes' % (n.split('.')[-1], cache[n])


def game(sites):
    return [s for s in sites if s['class_'] != NOT_GAME_CLASS]


def write_report(out, sites):
    w = out.write
    g = game(sites)
    n_open = sum(1 for s in g if s['class_'] == OPEN_CLASS)
    n_kept = len(g) - n_open
    w('# Not-ported triage (generated by `tools/scripts/np_triage.py`; do not edit by hand)\n\n')
    w('Sites: %d scanned: %d game paths, of which %d open and %d kept as D (`tools/scripts/np_kept.txt`); '
      '%d harness, %d client / diagnostics.\n\n'
      % (len(sites), len(g), n_open, n_kept, sum(1 for s in sites if s['effort'] == 'T'),
         sum(1 for s in sites if s['effort'] == 'X')))
    w('Class: `open` = a game-path panic not in the allowlist; `D (kept)` = the panic stays on purpose (reason and note in '
      'the list and in docs/NOT_PORTED.md). Effort is a guess (script header).\n\n')
    w('## By area and class (game paths)\n\n| area | open | D (kept) | total |\n|---|---|---|---|\n')
    byarea = collections.defaultdict(collections.Counter)
    for s in g:
        byarea[s['area']][s['class_']] += 1
    for ar in sorted(byarea, key=lambda k: (-sum(byarea[k].values()), k)):
        c = byarea[ar]
        w('| %s | %d | %d | %d |\n' % (ar, c[OPEN_CLASS], c[KEPT_CLASS], sum(c.values())))
    w('\n## By batch (game paths; effort of the open sites)\n\n| batch | open | S0 | S1 | M | D (kept) | top areas |\n'
      '|---|---|---|---|---|---|---|\n')
    bb = collections.defaultdict(list)
    for s in g:
        bb[s['batch']].append(s)
    for b in sorted(bb):
        op = [s for s in bb[b] if s['class_'] == OPEN_CLASS]
        c = collections.Counter(s['effort'] for s in op)
        kept = sum(1 for s in bb[b] if s['class_'] == KEPT_CLASS)
        areas = collections.Counter(s['area'] for s in bb[b]).most_common(4)
        w('| %s | %d | %d | %d | %d | %d | %s |\n' % (b, len(op), c['S0'], c['S1'], c['M'], kept,
                                                    ', '.join('%s %d' % x for x in areas)))
    w('\n## All sites, grouped by batch\n')
    for b in sorted(bb):
        w('\n### %s (%d)\n\n| site | kind | class | eff | message | vanilla | fn |\n|---|---|---|---|---|---|---|\n' % (b, len(bb[b])))
        for s in bb[b]:
            cls = s['class_'] + (' ' + s['note'] if s['note'] else '')
            extra = s['vanilla'] + ((' (' + s['overrides'] + ')') if s['overrides'] else '')
            w('| `%s` | %s | %s | %s | %s | %s | %s |\n' % (s['site'], s['kind'], cls, s['effort'], esc(s['msg'])[:110],
                                                          esc(extra), s['fn']))


def write_not_ported(sites, root):
    g = game(sites)
    op = sorted([s for s in g if s['class_'] == OPEN_CLASS], key=lambda s: (s['path'], s['line']))
    kept = sorted([s for s in g if s['class_'] == KEPT_CLASS], key=lambda s: (s['path'], s['line']))
    areas = collections.defaultdict(collections.Counter)
    for s in g:
        areas[s['area']][s['class_']] += 1
    buf = io.StringIO()
    w = buf.write
    w('# Not-ported sites (generated; do not edit by hand)\n\n')
    w('Made by `python -I tools/scripts/np_triage.py --write-not-ported`: it scans `crates/**/*.rs` for every panic, assert, '
      'expect, `todo!` or `unimplemented!` whose message says "not ported" (comments excluded). A site listed in '
      '`tools/scripts/np_kept.txt` is **D (kept)**: the panic stays on purpose, because no play input reaches it or vanilla '
      'throws too; the reason and the note that proved it are in the table below. Every other game-path site is **open** '
      '(effort `D?` on an open site: the message reads as defensive, but no note proved it yet). '
      'Harness sites (`crates/*/tests`) and client / diagnostic text are not counted.\n\n')
    w('`python -I tools/scripts/np_triage.py --check` (run by verify.py) fails when a game-path site is neither kept nor a row '
      'here, or a row / allowlist entry no longer matches the source. It matches file and message, not line numbers, so '
      'regenerate after a change: `--write-not-ported`. Full detail (effort guesses, vanilla names): docs/reports/np-triage.md.\n\n')
    w('Counts: %d game-path sites, %d open, %d D (kept).\n\n' % (len(g), len(op), len(kept)))
    w('| area | open | D (kept) | total |\n|---|---|---|---|\n')
    for ar in sorted(areas, key=lambda k: (-sum(areas[k].values()), k)):
        c = areas[ar]
        w('| %s | %d | %d | %d |\n' % (ar, c[OPEN_CLASS], c[KEPT_CLASS], sum(c.values())))
    w('\n## Open (%d)\n\n| site | kind | effort | message | fn |\n|---|---|---|---|---|\n' % len(op))
    for s in op:
        eff = 'D?' if s['effort'] == 'D' else s['effort']  # the message rule says defensive, but no note proved it
        w('| `%s` | %s | %s | %s | %s |\n' % (s['site'], s['kind'], eff, esc(s['msg']), s['fn']))
    w('\n## D (kept) (%d): the panic stays\n\n| site | message | reason | note |\n|---|---|---|---|\n' % len(kept))
    for s in kept:
        w('| `%s` | %s | %s | %s |\n' % (s['site'], esc(s['msg']), esc(s['reason']), s['note']))
    return buf.getvalue()


def parse_not_ported(text):
    """(path, message, table) for every row of the Open and D (kept) tables; table is 'open' or 'kept'."""
    rows = []
    table = None
    for line in text.splitlines():
        if line.startswith('## Open'):
            table = 'open'
            continue
        if line.startswith('## D (kept)'):
            table = 'kept'
            continue
        if table is None or not line.startswith('| `'):
            continue
        cells = unesc_cells(line)
        site = cells[0].strip('`')
        path = site.rsplit(':', 1)[0]
        msg = cells[3] if table == 'open' else cells[1]
        rows.append((path, msg, table))
    return rows


def check(root, sites, kept, matched):
    """Returns the list of problems (empty = pass)."""
    problems = []
    npm = os.path.join(root, *NOT_PORTED_MD.split('/'))
    if not os.path.exists(npm):
        return ['%s is missing: run python -I tools/scripts/np_triage.py --write-not-ported' % NOT_PORTED_MD]
    with open(npm, encoding='utf-8') as fh:
        rows = parse_not_ported(fh.read())
    listed_open = collections.Counter((p, m) for p, m, t in rows if t == 'open')
    listed_kept = collections.Counter((p, m) for p, m, t in rows if t == 'kept')
    for s in game(sites):
        if s['class_'] == KEPT_CLASS:
            continue
        key = (s['path'], s['msg'])
        if listed_open[key] > 0:
            listed_open[key] -= 1
        else:
            problems.append('not kept and not listed in %s: %s  "%s"' % (NOT_PORTED_MD, s['site'], s['msg']))
    for (p, m), n in listed_open.items():
        if n > 0:
            problems.append('%s lists an open site that is gone: %s  "%s" (regenerate)' % (NOT_PORTED_MD, p, m))
    kept_sites = collections.Counter((s['path'], s['msg']) for s in game(sites) if s['class_'] == KEPT_CLASS)
    for (p, m), n in listed_kept.items():
        if kept_sites[(p, m)] < n:
            problems.append('%s lists a kept site that is gone: %s  "%s" (regenerate)' % (NOT_PORTED_MD, p, m))
    for e in kept:
        if e['line'] in matched:
            continue
        problems.append('%s:%d matches no site (ported or moved): %s:%s (remove the line)'
                        % (KEPT_LIST.replace('\\', '/'), e['line'], e['path'], e['sub']))
    return problems


def run_check(root, sites, kept, matched):
    problems = check(root, sites, kept, matched)
    g = game(sites)
    if problems:
        print('np-triage check FAILED: %d problem(s)' % len(problems))
        for p in problems:
            print('  ' + p)
        return 1
    n_kept = sum(1 for s in g if s['class_'] == KEPT_CLASS)
    print('np-triage check OK: %d game-path sites (%d open, all in %s; %d kept D)'
          % (len(g), len(g) - n_kept, NOT_PORTED_MD.replace('\\', '/'), n_kept))
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument('--csv', action='store_true')
    ap.add_argument('-o', '--out', default=None)
    ap.add_argument('--root', default=DEFAULT_ROOT)
    ap.add_argument('--write-not-ported', action='store_true', help='regenerate docs/NOT_PORTED.md')
    ap.add_argument('--check', action='store_true', help='exit 1 on a not-ported site that is neither kept nor listed')
    a = ap.parse_args(argv)
    root = os.path.abspath(a.root)
    try:
        kept = load_kept(os.path.join(root, *KEPT_LIST.split('/')))
    except ValueError as e:
        print('np-triage: %s' % e, file=sys.stderr)
        return 1
    sites, matched = scan(root, kept)
    add_overrides(root, sites)
    if a.check:
        return run_check(root, sites, kept, matched)
    if a.write_not_ported:
        path = os.path.join(root, *NOT_PORTED_MD.split('/'))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, 'w', encoding='utf-8', newline='\n') as fh:
            fh.write(write_not_ported(sites, root))
        print('wrote %s' % path)
        return 0
    out = io.StringIO()
    if a.csv:
        wr = csv.writer(out, lineterminator='\n')
        wr.writerow(['site', 'kind', 'class', 'reason', 'area', 'batch', 'effort', 'message', 'vanilla', 'fn'])
        for s in sites:
            wr.writerow([s['site'], s['kind'], s['class_'], s['reason'], s['area'], s['batch'], s['effort'], s['msg'],
                         s['vanilla'], s['fn']])
    else:
        write_report(out, sites)
    if a.out:
        os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
        with open(a.out, 'w', encoding='utf-8', newline='\n') as fh:
            fh.write(out.getvalue())
    else:
        sys.stdout.write(out.getvalue())
    return 0


if __name__ == '__main__':
    sys.exit(main())
