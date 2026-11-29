#!/usr/bin/env python3
"""Compares two same-size PNGs: prints per-band difference stats and writes a sheet with
both images and an amplified difference, stacked. Usage: imgdiff.py a.png b.png sheet.png [band_tops...]"""
import struct, sys, zlib

def read_png(path):
    data = open(path, 'rb').read()
    pos, w, h, ctype, idat = 8, 0, 0, 0, b''
    while pos < len(data):
        n = struct.unpack('>I', data[pos:pos + 4])[0]
        t, c = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if t == b'IHDR':
            w, h = struct.unpack('>II', c[:8]); ctype = c[9]
        elif t == b'IDAT':
            idat += c
    bpp = 4 if ctype == 6 else 3
    raw, stride, rows, prev, i = zlib.decompress(idat), w * bpp, [], bytearray(w * bpp), 0
    for _ in range(h):
        f = raw[i]; i += 1
        line = bytearray(raw[i:i + stride]); i += stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]; c = prev[x - bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + b) & 255
            elif f == 3: line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c; pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append([tuple(line[x * bpp:x * bpp + 3]) for x in range(w)]); prev = line
    return w, h, rows

def write_png(path, w, h, rows):
    raw = b''.join(b'\x00' + bytes(v for px in r for v in px) for r in rows)
    def chunk(t, d): return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    open(path, 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw, 6)) + chunk(b'IEND', b''))

a_path, b_path, out = sys.argv[1:4]
bands = [int(v) for v in sys.argv[4:]] or [0]
w, h, a = read_png(a_path)
w2, h2, b = read_png(b_path)
assert (w, h) == (w2, h2), f'sizes differ: {w}x{h} vs {w2}x{h2}'
diff = [[tuple(min(255, abs(p - q) * 4) for p, q in zip(pa, pb)) for pa, pb in zip(ra, rb)] for ra, rb in zip(a, b)]
edges = bands + [h]
for top, bottom in zip(edges, edges[1:]):
    vals = [max(abs(p - q) for p, q in zip(pa, pb)) for ra, rb in zip(a[top:bottom], b[top:bottom]) for pa, pb in zip(ra, rb)]
    ink = sum(1 for v in vals if v > 0)
    print(f'rows {top:4}-{bottom:4}: max {max(vals):3}  mean {sum(vals) / len(vals):5.2f}  >16: {sum(1 for v in vals if v > 16):6}  >64: {sum(1 for v in vals if v > 64):5}  differing px {ink}')
white = [(255, 255, 255)] * w
write_png(out, w, h * 3 + 20, a + [white] * 10 + b + [white] * 10 + diff)
