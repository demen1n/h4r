#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for what armies and buildings see on the map.

Executes, whole, the function that marks the tiles one object sees (fabb0, decomp/fog.md)
for a list of objects one after another into the same overlay, as the game does when it
works out what a team still sees after somebody has left (e0d70):

- the circle around the middle of the object's footprint,
- the square two tiles around an army, where the anti-stealth is one level better,
- the better of two objects' anti-stealth on a tile that both see,
- the edge of the map, a diamond inside a square.

Fixture boundary: the virtual getters of the object (radius +0x30, anti-stealth +0x24,
the square +0x28), the size of its footprint and the rows of the map are supplied values.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

HEAP = 0x7000000
OBJECT, VTABLE, VBTABLE, INFO_VTABLE = HEAP, HEAP + 0x100, HEAP + 0x200, HEAP + 0x220
MODEL, MODEL_VTABLE, SIZE_CODE = HEAP + 0x300, HEAP + 0x310, HEAP + 0x380
MAP, MAP_LAYOUT, MAP_BODY, ROWS = HEAP + 0x400, HEAP + 0x420, HEAP + 0x440, HEAP + 0x500
OVERLAY, CELLS = HEAP + 0x1000, HEAP + 0x2000


def diamond(size):
    """The columns of each row that are on the map (decomp/h4c.md)."""
    half = size // 2
    return [(abs(half - 1 - r) if r < half else r - half, half + 1 + r if r < half else size - (r - half))
            for r in range(size)]


class Bench:
    def __init__(self, exe, size):
        self.o = o = reference.Original(exe)
        o.uc.mem_map(HEAP, 0x20000)
        self.size = size
        self.rows = [(max(0, a), min(size, b)) for a, b in diamond(size)]
        o.word(MAP + 4, MAP_LAYOUT)
        o.word(MAP_LAYOUT + 8, MAP_BODY)
        o.word(MAP_BODY + 4, size)
        o.word(MAP_BODY + 0x18, ROWS)
        for i, (start, end) in enumerate(self.rows):
            o.uc.mem_write(ROWS + 8 * i, struct.pack('<ii', start, end))
        o.word(OBJECT, VTABLE)
        o.word(OBJECT + 0x18, VBTABLE)
        o.word(OBJECT + 0x24, MAP)
        o.word(VBTABLE + 4, 0x40)
        o.word(OBJECT + 0x18 + 0x40, INFO_VTABLE)
        o.word(INFO_VTABLE + 0x30, o.accessor(3, MODEL, pop=0))
        o.word(MODEL, MODEL_VTABLE)
        o.word(MODEL_VTABLE + 0x10, SIZE_CODE)

    def look(self, lookers):
        """The anti-stealth of every tile the lookers see, -9 where nobody does."""
        o = self.o
        o.uc.mem_write(OVERLAY, struct.pack('<iiiiiI', 0, 0, self.size, self.size, 0, CELLS))
        o.uc.mem_write(CELLS, bytes(8 * self.size * self.size))
        for row, col, rows, cols, radius, anti_stealth, near in lookers:
            o.uc.mem_write(OBJECT + 0x28, struct.pack('<iiii', 1, row, col, 0))
            o.word(VTABLE + 0x24, o.accessor(0, anti_stealth & 0xffffffff, pop=0))
            o.word(VTABLE + 0x28, o.accessor(1, near, pop=0))
            o.word(VTABLE + 0x30, o.accessor(2, radius, pop=0))
            # the footprint's size goes to where the argument points: mov eax,[esp+4];
            # mov dword [eax],rows; mov dword [eax+4],cols; ret 4
            o.uc.mem_write(SIZE_CODE, b'\x8b\x44\x24\x04\xc7\x00' + struct.pack('<i', rows)
                           + b'\xc7\x40\x04' + struct.pack('<i', cols) + b'\xc2\x04\x00')
            o.uc.ctl_remove_cache(SIZE_CODE, SIZE_CODE + 32)
            o.uc.ctl_remove_cache(reference.HEAP + 0x2000, reference.HEAP + 0x2100)
            o.call(0xfabb0, (0, OVERLAY), this=OBJECT)
        cells = o.uc.mem_read(CELLS, 8 * self.size * self.size)
        seen = []
        for i in range(self.size * self.size):
            level, known = struct.unpack_from('<iB', cells, 8 * i)
            seen.append(level if known else -9)
        return seen


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=300)
    args = parser.parse_args()
    bench = Bench(args.exe, 40)
    rng = random.Random(33)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# fabb0 for each looker (row col rows cols radius anti_stealth near), on a map of 40',
             '# columns of the rows: ' + ' '.join('{}-{}'.format(*r) for r in bench.rows),
             '# lookers; ... -> runs of tiles row by row: count and level, a = nobody sees it,',
             '# b..g = anti-stealth -1..4']
    for _ in range(args.count):
        lookers = []
        for _ in range(rng.choice((1, 1, 2, 3))):
            army = rng.random() < 0.6
            row = rng.randrange(40)
            start, end = bench.rows[row]
            rows, cols = (1, 1) if army else (rng.randint(1, 8), rng.randint(1, 8))
            radius = rng.randint(0, 16) if army else rng.randint(1, 24)
            lookers.append((row, rng.randrange(start, end), rows, cols, radius, rng.randint(-1, 4), 2 if army else 0))
        runs = []
        for level in bench.look(lookers):
            letter = 'a' if level == -9 else chr(ord('b') + level + 1)
            if runs and runs[-1][1] == letter:
                runs[-1][0] += 1
            else:
                runs.append([1, letter])
        lines.append('; '.join(' '.join(map(str, l)) for l in lookers) + ' -> ' + ''.join('{}{}'.format(*r) for r in runs))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe fixtures of map vision'.format(args.count))


if __name__ == '__main__':
    main()
