"""regcmp.py DIR_A DIR_B: compares two world directories' region files chunk by chunk (decompressed chunk NBT bytes;
the header's timestamp table is wall-clock and ignored). Prints the number of chunks compared and any difference."""
import os
import struct
import sys
import zlib


def chunks(path):
    data = open(path, 'rb').read()
    out = {}
    for i in range(1024):
        off = struct.unpack('>I', data[i * 4:i * 4 + 4])[0]
        if off == 0:
            continue
        sector, count = off >> 8, off & 0xFF
        base = sector * 4096
        length = struct.unpack('>I', data[base:base + 4])[0]
        kind = data[base + 4]
        body = data[base + 5:base + 4 + length]
        out[i] = zlib.decompress(body) if kind == 2 else body
    return out


def main():
    a, b = sys.argv[1], sys.argv[2]
    n = 0
    bad = 0
    files = set()
    for root in (a, b):
        for d, _, fs in os.walk(root):
            for f in fs:
                if f.endswith('.mca'):
                    files.add(os.path.relpath(os.path.join(d, f), root))
    for rel in sorted(files):
        pa, pb = os.path.join(a, rel), os.path.join(b, rel)
        if not (os.path.exists(pa) and os.path.exists(pb)):
            print('only in one:', rel)
            bad += 1
            continue
        ca, cb = chunks(pa), chunks(pb)
        if ca.keys() != cb.keys():
            print('different chunk sets:', rel)
            bad += 1
        for k in ca.keys() & cb.keys():
            n += 1
            if ca[k] != cb[k]:
                bad += 1
                if bad < 10:
                    print('differs:', rel, k, len(ca[k]), len(cb[k]))
    print(f'{len(files)} region files, {n} chunks compared, {bad} differences')


main()
