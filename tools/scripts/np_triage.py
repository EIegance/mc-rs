#!/usr/bin/env python
"""Machine triage of the "not ported" sites (NP0).

Scans crates/**/*.rs for every panic / assert / expect whose message says "not ported" (and every `todo!` /
`unimplemented!`), classifies each site and writes a markdown report (default stdout; docs/reports/np-triage.md
is the committed copy) or CSV.

Columns: site (file:line), kind (arm = a `_ =>` / `other =>` match arm, guard = assert!/if-guard, else = let-else,
expect, diag = a message that is only shown, not a panic), area, batch, effort, message, vanilla names, enclosing
Rust fn, doc tag (REACHABLE / FALLBACK from docs/NOT_PORTED.md when its row names the file within 60 lines).

Effort (a GUESS from the message and the shape of the site; refine in the first ten minutes of the batch):
  S0  mechanical: one arm, vanilla runs the base-class behaviour or a one-line table entry; Haiku can do it
  S1  small: one vanilla method per arm, a few branches / random draws; Sonnet
  M   medium or more: ordering across ticks, new entity state, identity-hash order, a new subsystem
  D   defensive: unreachable in play (an entity that left the world, a malformed tag where vanilla itself throws,
      an index that vanilla crashes on); keep the panic, no work
  T   test or probe harness (crates/*/tests), not game behaviour
  X   not a game path (client UI, render, diagnostics text)

Usage: python -I tools/scripts/np_triage.py [--csv] [-o FILE] [--root DIR]
"""
import argparse
import collections
import csv
import io
import os
import re
import sys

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
    if re.search(r'assert(_eq)?!\($', ' '.join(l.strip() for l in lines[max(0, i - 4):i])) or re.search(r'assert(_eq)?!\(\s*$', back) or             re.search(r'assert!\(\s*[^;]*,\s*"', back):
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


def scan(root):
    sites = []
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
                sites.append(dict(site='%s:%d' % (rel, i + 1), path=rel, line=i + 1, kind=kind, area=area_of(key_path),
                                  batch=batch, effort=eff, msg=msg, vanilla=', '.join(vanilla_names(msg)),
                                  fn=enclosing_fn(lines, i)))
    sites.sort(key=lambda s: (s['path'], s['line']))
    return sites


def doc_tags(root):
    out = collections.defaultdict(list)
    p = os.path.join(root, 'docs', 'NOT_PORTED.md')
    if not os.path.exists(p):
        return out
    for l in open(p, encoding='utf-8', errors='replace'):
        m = re.search(r'`(crates/[^`:]+):(\d+)`', l)
        t = re.search(r'\b(REACHABLE|FALLBACK|GONE|PORTED)\b', l)
        if m and t:
            out[m.group(1)].append((int(m.group(2)), t.group(1)))
    return out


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
    return t.replace('|', '\\|').replace('`', "'")


def report(out, sites):
    w = out.write
    game = [s for s in sites if s['effort'] not in ('T', 'X')]
    live = [s for s in game if s['effort'] != 'D']
    w('# Not-ported triage (generated by `tools/scripts/np_triage.py`; do not edit by hand)\n\n')
    w('Sites: %d scanned, %d game paths, of which %d live (clearable) and %d defensive (keep the panic); %d harness, %d client / diagnostics.\n\n'
      % (len(sites), len(game), len(live), len(game) - len(live),
         sum(1 for s in sites if s['effort'] == 'T'), sum(1 for s in sites if s['effort'] == 'X')))
    w('Effort is a guess (script header): S0 mechanical, S1 small, M medium, D defensive, T harness, X not a game path. '
      '"doc" is the tag of the matching row in docs/NOT_PORTED.md.\n\n')
    w('## By area and effort (game paths)\n\n| area | S0 | S1 | M | D | total |\n|---|---|---|---|---|---|\n')
    byarea = collections.defaultdict(collections.Counter)
    for s in game:
        byarea[s['area']][s['effort']] += 1
    for ar in sorted(byarea, key=lambda k: (-sum(byarea[k].values()), k)):
        c = byarea[ar]
        w('| %s | %d | %d | %d | %d | %d |\n' % (ar, c['S0'], c['S1'], c['M'], c['D'], sum(c.values())))
    w('\n## By batch\n\n| batch | sites | S0 | S1 | M | D/T/X | top areas |\n|---|---|---|---|---|---|---|\n')
    bb = collections.defaultdict(list)
    for s in sites:
        bb[s['batch']].append(s)
    for b in sorted(bb):
        c = collections.Counter(s['effort'] for s in bb[b])
        areas = collections.Counter(s['area'] for s in bb[b]).most_common(4)
        w('| %s | %d | %d | %d | %d | %d | %s |\n' % (b, len(bb[b]), c['S0'], c['S1'], c['M'], c['D'] + c['T'] + c['X'],
                                                    ', '.join('%s %d' % x for x in areas)))
    w('\n## All sites, grouped by batch\n')
    for b in sorted(bb):
        w('\n### %s (%d)\n\n| site | kind | eff | doc | message | vanilla | fn |\n|---|---|---|---|---|---|---|\n' % (b, len(bb[b])))
        for s in bb[b]:
            extra = s['vanilla'] + ((' (' + s['overrides'] + ')') if s['overrides'] else '')
            w('| `%s` | %s | %s | %s | %s | %s | %s |\n' % (s['site'], s['kind'], s['effort'], s['doc'], esc(s['msg'])[:110], esc(extra), s['fn']))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--csv', action='store_true')
    ap.add_argument('-o', '--out', default=None)
    ap.add_argument('--root', default=os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..'))
    a = ap.parse_args()
    root = os.path.abspath(a.root)
    sites = scan(root)
    tags = doc_tags(root)
    cache = {}
    for s in sites:
        best = None
        for ln, t in tags.get(s['path'], []):
            if abs(ln - s['line']) <= 60 and (best is None or abs(ln - s['line']) < best[0]):
                best = (abs(ln - s['line']), t)
        s['doc'] = best[1] if best else ''
        s['overrides'] = ''
        if s['batch'].startswith('B3') and s['vanilla']:
            n = s['vanilla'].split(',')[0].strip()
            if n not in cache:
                cache[n] = vanilla_override_count(root, n)
            if cache[n] is not None:
                s['overrides'] = '%s: %d Block classes' % (n.split('.')[-1], cache[n])
    out = io.StringIO()
    if a.csv:
        wr = csv.writer(out, lineterminator='\n')
        wr.writerow(['site', 'kind', 'area', 'batch', 'effort', 'doc', 'message', 'vanilla', 'fn', 'overrides'])
        for s in sites:
            wr.writerow([s['site'], s['kind'], s['area'], s['batch'], s['effort'], s['doc'], s['msg'], s['vanilla'], s['fn'], s['overrides']])
    else:
        report(out, sites)
    if a.out:
        os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
        with open(a.out, 'w', encoding='utf-8', newline='\n') as fh:
            fh.write(out.getvalue())
    else:
        sys.stdout.write(out.getvalue())


if __name__ == '__main__':
    main()
