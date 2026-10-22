"""D144 end-to-end: entities the port cannot make survive a load and a save of a world directory.

1. The ORIGINAL server generates a world (its spawn area; `Done (`, then `stop`).
2. Vanilla entities of kinds the port does not make (Villager, Painting, ItemFrame, MinecartRideable) are written into
   chunks of that world, next to a pig the port does make (the region files are rewritten by this script with a small
   typed NBT codec; the original reads them as it would any file).
3. mc_serve opens the copy (it loads the spawn area), stops (which saves every loaded chunk).
4. The ORIGINAL server opens mc_serve's copy and re-saves it.

Every entity kind must have the same count before and after (per kind, per region set): the unported ones are kept
verbatim by the port, the pig is the port's. TileEntities are checked the same way.

Run: cargo build --release -p mc-server && python -I tools/scripts/check_unported_entities.py
Needs vendor-private/1.6.4/server.jar and tools/jdk/zulu8 (tools/scripts/setup_reference.py fetch / the toolchains).
Works in a gitignored run/ folder.
"""
import collections
import gzip
import shutil
import struct
import sys
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
from check_world_export import free_ports, stop_after  # noqa: E402

# ---- typed NBT: a compound is a dict name -> (tag type, value); a list is (element type, [values])

def _read(b, i, t):
    if t == 1:
        return struct.unpack('>b', b[i:i + 1])[0], i + 1
    if t == 2:
        return struct.unpack('>h', b[i:i + 2])[0], i + 2
    if t == 3:
        return struct.unpack('>i', b[i:i + 4])[0], i + 4
    if t == 4:
        return struct.unpack('>q', b[i:i + 8])[0], i + 8
    if t == 5:
        return struct.unpack('>f', b[i:i + 4])[0], i + 4
    if t == 6:
        return struct.unpack('>d', b[i:i + 8])[0], i + 8
    if t == 7:
        n = struct.unpack('>i', b[i:i + 4])[0]
        return bytes(b[i + 4:i + 4 + n]), i + 4 + n
    if t == 8:
        n = struct.unpack('>H', b[i:i + 2])[0]
        return bytes(b[i + 2:i + 2 + n]).decode('utf8'), i + 2 + n
    if t == 9:
        et = b[i]
        n = struct.unpack('>i', b[i + 1:i + 5])[0]
        i += 5
        items = []
        for _ in range(n):
            v, i = _read(b, i, et)
            items.append(v)
        return (et, items), i
    if t == 10:
        d = {}
        while True:
            tt = b[i]
            i += 1
            if tt == 0:
                return d, i
            n = struct.unpack('>H', b[i:i + 2])[0]
            k = bytes(b[i + 2:i + 2 + n]).decode('utf8')
            i += 2 + n
            v, i = _read(b, i, tt)
            d[k] = (tt, v)
    if t == 11:
        n = struct.unpack('>i', b[i:i + 4])[0]
        return list(struct.unpack('>%di' % n, b[i + 4:i + 4 + 4 * n])), i + 4 + 4 * n
    raise ValueError(f"tag {t}")


def _write(out, t, v):
    if t == 1:
        out += struct.pack('>b', v)
    elif t == 2:
        out += struct.pack('>h', v)
    elif t == 3:
        out += struct.pack('>i', v)
    elif t == 4:
        out += struct.pack('>q', v)
    elif t == 5:
        out += struct.pack('>f', v)
    elif t == 6:
        out += struct.pack('>d', v)
    elif t == 7:
        out += struct.pack('>i', len(v)) + v
    elif t == 8:
        data = v.encode('utf8')
        out += struct.pack('>H', len(data)) + data
    elif t == 9:
        et, items = v
        out += struct.pack('>bi', et, len(items))
        for item in items:
            _write(out, et, item)
    elif t == 10:
        for k, (tt, vv) in v.items():
            data = k.encode('utf8')
            out += struct.pack('>bH', tt, len(data)) + data
            _write(out, tt, vv)
        out += b'\x00'
    elif t == 11:
        out += struct.pack('>i', len(v)) + struct.pack('>%di' % len(v), *v)
    else:
        raise ValueError(f"tag {t}")


def root_bytes(root):
    out = bytearray([10]) + struct.pack('>H', 0)
    _write(out, 10, root)
    return bytes(out)


def read_region(path):
    """chunk index (z * 32 + x) -> the chunk's root compound (typed)."""
    b = path.read_bytes()
    chunks = {}
    for idx in range(1024):
        loc = struct.unpack('>I', b[idx * 4:idx * 4 + 4])[0]
        if loc == 0:
            continue
        off = (loc >> 8) * 4096
        n = struct.unpack('>i', b[off:off + 4])[0]
        typ = b[off + 4]
        raw = b[off + 5:off + 4 + n]
        data = zlib.decompress(raw) if typ == 2 else gzip.decompress(raw)
        root, _ = _read(data, 3 + struct.unpack('>H', data[1:3])[0], 10)
        chunks[idx] = root
    return chunks


def write_region(path, chunks):
    """chunks: index -> root compound (typed); written as zlib chunks, sector by sector."""
    header_loc = bytearray(4096)
    header_ts = bytearray(4096)
    sectors = []
    next_sector = 2
    now = int(time.time())
    for idx in sorted(chunks):
        data = zlib.compress(root_bytes(chunks[idx]))
        blob = struct.pack('>i', len(data) + 1) + bytes([2]) + data
        nsec = (len(blob) + 4095) // 4096
        blob += b'\x00' * (nsec * 4096 - len(blob))
        header_loc[idx * 4:idx * 4 + 4] = struct.pack('>I', (next_sector << 8) | nsec)
        header_ts[idx * 4:idx * 4 + 4] = struct.pack('>I', now)
        sectors.append(blob)
        next_sector += nsec
    path.write_bytes(bytes(header_loc) + bytes(header_ts) + b''.join(sectors))


# ---- the entities to inject (the fields Entity.writeNbt puts, then the kind's own)

def _base(id_, x, y, z):
    return {
        'id': (8, id_),
        'Pos': (9, (6, [float(x), float(y), float(z)])),
        'Motion': (9, (6, [0.0, 0.0, 0.0])),
        'Rotation': (9, (5, [90.0, 0.0])),
        'FallDistance': (5, 0.0),
        'Fire': (2, -1),
        'Air': (2, 300),
        'OnGround': (1, 1),
        'Dimension': (3, 0),
        'Invulnerable': (1, 0),
        'PortalCooldown': (3, 0),
        'UUIDMost': (4, 0x1234_5678_9ABC_DEF0 + int(x) * 1000 + int(z)),
        'UUIDLeast': (4, 0x0FED_CBA9_8765_4321 - int(y)),
    }


def injected(cx, cz):
    """Entities for chunk (cx, cz): the port's pig and four unported kinds, all inside the chunk."""
    x0, z0 = cx * 16, cz * 16
    out = []
    pig = _base('Pig', x0 + 4.5, 70.0, z0 + 4.5)
    pig.update({'Health': (2, 10), 'Age': (3, 0), 'InLove': (3, 0), 'HurtTime': (2, 0)})
    out.append(pig)
    villager = _base('Villager', x0 + 8.5, 80.0, z0 + 8.5)
    villager.update({'Health': (2, 20), 'Profession': (3, 1), 'Age': (3, 0)})
    out.append(villager)
    painting = _base('Painting', x0 + 2.0, 75.0, z0 + 2.0)
    painting.update({'Direction': (1, 2), 'Motive': (8, 'Kebab'), 'TileX': (3, x0 + 2), 'TileY': (3, 75), 'TileZ': (3, z0 + 2)})
    out.append(painting)
    frame = _base('ItemFrame', x0 + 12.0, 75.0, z0 + 12.0)
    frame.update({'Direction': (1, 1), 'TileX': (3, x0 + 12), 'TileY': (3, 75), 'TileZ': (3, z0 + 12), 'ItemRotation': (1, 0),
                  'Item': (10, {'id': (2, 1), 'Count': (1, 1), 'Damage': (2, 0)})})
    out.append(frame)
    cart = _base('MinecartRideable', x0 + 6.5, 80.0, z0 + 10.5)
    out.append(cart)
    return out


def inject(world, chunks_xz):
    """Appends the entities to the Level.Entities of each chunk in the world's region files."""
    for cx, cz in chunks_xz:
        path = world / 'region' / f'r.{cx >> 5}.{cz >> 5}.mca'
        chunks = read_region(path)
        idx = (cz & 31) * 32 + (cx & 31)
        level = chunks[idx]['Level'][1]
        ents = level.get('Entities', (9, (10, [])))[1][1]
        ents.extend(injected(cx, cz))
        level['Entities'] = (9, (10, ents))
        write_region(path, chunks)


def generated_chunks(world):
    """The chunks the original generated, nearest the origin first (the spawn area is around the spawn point)."""
    out = []
    for f in sorted((world / 'region').glob('r.*.*.mca')):
        _, rx, rz, _ = f.name.split('.')
        for idx in read_region(f):
            out.append((int(rx) * 32 + (idx & 31), int(rz) * 32 + (idx >> 5)))
    return sorted(out, key=lambda c: (abs(c[0]) + abs(c[1]), c))


def count(world):
    """(kind, id) -> count over every region file of the world, for Entities and TileEntities. An item entity is also
    counted by its stack size: ('ItemSize', item id) (the items legitimately merge while the world ticks; a merge
    keeps the total)."""
    c = collections.Counter()
    for f in sorted((world / 'region').glob('*.mca')):
        for root in read_region(f).values():
            level = root['Level'][1]
            for key in ('Entities', 'TileEntities'):
                for e in level.get(key, (9, (10, [])))[1][1]:
                    c[(key, e['id'][1])] += 1
                    if key == 'Entities' and e['id'][1] == 'Item':
                        stack = e['Item'][1]
                        c[('ItemSize', stack['id'][1])] += stack['Count'][1]
    return c


def strict(c):
    """The counts that must match between phases: every entity and block entity kind except the item stacks (their
    count drifts with merges), plus the total size of each item id (conserved by merging)."""
    return {k: v for k, v in c.items() if k != ('Entities', 'Item')}


def main():
    work = ROOT / 'run' / 'unported-check'
    shutil.rmtree(work, ignore_errors=True)
    gen = work / 'gen'
    gen.mkdir(parents=True)
    props = 'online-mode=false\nlevel-name=world\n'
    gen_port, ours_port, orig_port = free_ports(3)
    (gen / 'server.properties').write_text(props + 'server-port=%d\n' % gen_port)
    java = ROOT / 'tools' / 'jdk' / 'zulu8' / 'bin' / 'java.exe'
    jar = ROOT / 'vendor-private' / '1.6.4' / 'server.jar'
    exe = ROOT / 'target' / 'release' / 'mc_serve.exe'

    # 1. the original generates the spawn area
    log = stop_after([str(java), '-Xmx1G', '-cp', str(jar), 'net.minecraft.server.MinecraftServer', 'nogui'], 'Done (', cwd=gen)
    assert (gen / 'world' / 'level.dat').exists(), log[-2000:]

    # 2. inject into a copy
    start = work / 'start'
    shutil.copytree(gen / 'world', start / 'world')
    chunks_xz = generated_chunks(start / 'world')[:4]
    print('injecting into chunks', chunks_xz)
    inject(start / 'world', chunks_xz)
    before = count(start / 'world')

    # 3. mc_serve opens and saves it
    ours = work / 'ours'
    shutil.copytree(start / 'world', ours)
    out = stop_after([str(exe), '--world', str(ours), '--port', str(ours_port)], 'Done.')
    assert 'Stopping the server: saving' in out, out[-2000:]
    after_ours = count(ours)

    # 4. the original opens mc_serve's copy and re-saves it
    orig = work / 'orig'
    (orig).mkdir()
    (orig / 'server.properties').write_text(props + 'server-port=%d\n' % orig_port)
    shutil.copytree(ours, orig / 'world')
    log = stop_after([str(java), '-Xmx1G', '-cp', str(jar), 'net.minecraft.server.MinecraftServer', 'nogui'], 'Done (', cwd=orig)
    harmless = ('SocketException', 'ops.txt', 'white-list.txt')
    bad = [l for l in log.splitlines() if ('SEVERE' in l or 'Exception' in l) and not any(h in l for h in harmless)]
    after_orig = count(orig / 'world')

    def show(name, c):
        print(f'{name}:')
        for k in sorted(set(c)):
            print(f'  {k[0]:13} {k[1]:20} {c[k]}')

    show('before (injected, original-generated world)', before)
    show('after mc_serve (loaded, stopped, saved)', after_ours)
    show('after the original re-saved mc_serve\'s copy', after_orig)
    ok = strict(before) == strict(after_ours)
    if bad:
        print('original server problems:', *bad[:10], sep='\n  ')
    print('item stacks (informational; they merge while the world ticks): before %d, mc_serve %d, original %d'
          % (before[('Entities', 'Item')], after_ours[('Entities', 'Item')], after_orig[('Entities', 'Item')]))
    print('mc_serve keeps every entity and block entity: ' + ('OK' if ok else 'FAILED'))
    print('original loads and re-saves mc_serve\'s copy: '
          + ('OK' if not bad and strict(after_orig) == strict(after_ours) else 'DIFFERS (see above)'))
    sys.exit(0 if ok else 1)


if __name__ == '__main__':
    main()
