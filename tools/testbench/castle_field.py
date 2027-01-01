#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the field of a siege (decomp/siege.md).

Executes the preparation of the field (1615a0) from its start to 1618fc, where the obstacles
come: the ground under each part of the castle becomes level (1619a0, 185d30), the rows of the
castle (+0x5c, +0x64), the moat (161a40, 185fa0), the cells from the ground (185c10, 1632e0,
1633a0), the castle itself (162400, 162970, the constructors 2377f0 and 1bfa60, the pieces in
the cells 237940, 237ab0, 156630, 1639b0, 163870), no preset (162aa0) and the edges (162cb0).
On its own: the level of a town's castle (15af0) and the name of its layout (1605b0).

Supplied: the layout and the models of its parts - sizes, pieces, kinds - instead of the
resources (206f50, 17e950); the ground before the castle (by the formulas in `ground_of`, so
that the vectors stay small). Replaced: constructors of a piece (476740, 476910), which load
pictures; everything that only shows things: 163250 and 163100 (the height a picture stands
at), 164b20, 164b40, 238600, f380, 163850, 348910, 348a60, 1c0e40, 183dc0, 177c30, 396060, 10bf50 (cached maps of the field: none). For the name
of a layout also the loading of the layout itself.

`--inputs FILE` takes the castles from a file instead of making them up: lines
`level | part part ...`, as in the output. So can the game's own be compared, without
publishing them.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('siege_field', Path(__file__).with_name('siege_field.py'))
siege = importlib.util.module_from_spec(spec)
spec.loader.exec_module(siege)
BASE = siege.BASE
PAVEMENT = 0x25
TOWNS = 6


def ground_of(row, col):
    """Terrain with its second kind (+32), and the height of the vertex. The test has the same."""
    terrain = 1 + (row // 4 * 3 + col // 5 * 2) % 8
    return terrain + 32 * ((3 * row + 5 * col) % 7 == 0), 100 + (row * row + 3 * col) % 23 * 2


def side_of(rows, cols, kind, blocks):
    """How big the square pieces of a model are (238690; obstacle_segments.py has the exe's)."""
    while cols:
        rows, cols = cols, rows % cols
    return rows if blocks or kind == siege.TOWER else 1


class Bench(siege.SiegeBench):
    def __init__(self, exe):
        super().__init__(exe)
        zero = lambda this, arg: 0  # noqa: E731
        for rva, pop in ((0x163250, 8), (0x163100, 4), (0xf380, 4), (0x163850, 4), (0x348910, 8), (0x348a60, 0),
                         (0x177c30, 4), (0x396060, 8), (0x1d46f0, 0), (0x1d46e0, 0)):
            self.hook(rva, zero, pop)
        self.hook(0x10bf50, zero, pop=0)
        self.hook(0x4ed0af, lambda this, arg: 1, pop=0)
        self.hook(0x164b40, self.two_zeros, pop=8)
        self.hook(0x238600, self.two_zeros, pop=0)
        self.hook(0x1c0e40, self.no_text, pop=4)
        self.hook(0x183dc0, lambda this, arg: self.one, pop=0)
        self.hook(0x206f50, self.find_model, pop=0)
        self.hook(0x17e950, self.model_of, pop=8)
        self.hook(0x476740, lambda this, arg: self.next_piece(self.o.read_word(arg(2) + 8)), pop=12)
        self.hook(0x476910, lambda this, arg: self.next_piece(self.part), pop=8)
        # fld1; ret: the scale of the pictures.
        self.uc.mem_write(BASE + 0x164b20, b'\xd9\xe8\xc3')
        self.leave_at(0x1618fc, 'done')
        self.names = {}
        self.hook(0x182af0, self.layout_named, pop=4)
        self.hook(0x17eb10, self.layout_taken, pop=8)
        self.one = self.point(1)
        self.terrain = self.alloc(0x100)
        self.call(0x185300, this=self.terrain)
        self.mark = self.o.arena_next

    def two_zeros(self, this, arg):
        self.uc.mem_write(arg(1), bytes(8))
        return arg(1)

    def no_text(self, this, arg):
        self.uc.mem_write(arg(1), bytes(16))
        return arg(1)

    def find_model(self, this, arg):
        """A cached pointer: +4 what counts the references, +8 here the number of the part."""
        index = (arg(2) - self.layout) // 0x18
        self.uc.mem_write(arg(1), struct.pack('<III', self.cache, self.cache, index))
        return arg(1)

    def model_of(self, this, arg):
        self.part = self.o.read_word(this + 8)
        self.uc.mem_write(arg(1), struct.pack('<II', 0, self.models[self.part]))
        return arg(1)

    def layout_named(self, this, arg):
        """The exe makes an entry of its cache for each layout by the name after `castle.`."""
        self.o.word(this + 4, 1000)
        self.names[this] = self.uc.mem_read(self.o.read_word(arg(1) + 4), 40).split(b'\0')[0].decode('ascii')
        return this

    def layout_taken(self, this, arg):
        self.taken = self.names[self.o.read_word(this + 4)]
        self.uc.mem_write(arg(1), struct.pack('<II', 0, self.cache))
        return arg(1)

    def layout_name(self, town, level):
        self.taken = None
        self.call(0x1605b0, (self.alloc(16), level, town))
        return self.taken

    def castle_level(self, built):
        town = self.alloc(0x100)
        self.o.word(town, built)
        return self.call(0x15af0, this=town + 0x84)

    def next_piece(self, part):
        kind, _, (rows, cols), _, blocks = self.parts[part]
        piece = self.obstacle(kind, None, side_of(rows, cols, kind, blocks), blocks)
        return piece

    def obstacle(self, kind, corner, size, blocks=1, height=0):
        """A piece without a place yet."""
        keep, self.place = self.place, lambda *_: None
        try:
            return super().obstacle(kind, corner or (0, 0), size, blocks, height)
        finally:
            self.place = keep

    def grid(self, at, entry):
        """A grid of the ground: [(row, first column, address of it, number of columns)]."""
        o = self.o
        table, data = o.read_word(o.read_word(at + 0x14) + 8), o.read_word(at + 0x20)
        rows = []
        for r in range(o.read_word(at)):
            offset, start, end = struct.unpack('<iii', self.uc.mem_read(table + 12 * r, 12))
            rows.append((r, start, data + entry * (offset + start), end - start))
        return rows

    def model(self, kind, rows, cols, blocks):
        """A compound model: +0 its size, +0xc its pieces, +0x18 its kind. A piece: +0x90 size,
        +0x94 its place in the model."""
        o, model, side = self.o, self.alloc(0x40), side_of(rows, cols, kind, blocks)
        pieces = []
        for x in range(0, rows, side):
            for y in range(0, cols, side):
                piece = self.alloc(0xa0)
                o.word(piece + 4, 1000)
                self.uc.mem_write(piece + 0x88, struct.pack('<iiiii', kind, 0, side, 16 * x, 16 * y))
                pieces.append(piece)
        vector = self.alloc(4 * len(pieces))
        self.uc.mem_write(vector, struct.pack('<%dI' % len(pieces), *pieces))
        end = vector + 4 * len(pieces)
        self.uc.mem_write(model, struct.pack('<iiiIIIi', rows, cols, 0, vector, end, end, kind))
        return model

    def prepare(self, level, parts):
        o, uc = self.o, self.uc
        self.new_field(level)
        field = self.field
        for at in (0x44c, 0x538):
            o.word(field + at, self.list_head())
        self.cache = self.alloc(0x40)
        o.word(self.cache + 4, 1000)
        self.parts, self.models = parts, [self.model(k, *size, blocks) for k, _, size, _, blocks in parts]
        self.layout = self.alloc(0x18 * len(parts))
        for i, (_, position, _, _, _) in enumerate(parts):
            uc.mem_write(self.layout + 0x18 * i + 0x10, struct.pack('<ii', *position))
        end = self.layout + 0x18 * len(parts)
        castle = self.point(0, self.layout, end, end)
        ground = self.point(0, 0, self.terrain)
        # Tiles of 8 bytes, +0 terrain and second kind; vertices of 4, +0 height.
        tiles, vertices = self.grid(self.terrain + 4, 8), self.grid(self.terrain + 0x30, 4)
        for grid, entry, which in ((tiles, 8, 0), (vertices, 4, 1)):
            for row, start, at, count in grid:
                values = [ground_of(row, col)[which] for col in range(start, start + count)]
                uc.mem_write(at, b''.join(struct.pack('<I', v).ljust(entry, b'\0') for v in values))
        self.call(0x1615a0, (0, ground, 0, castle, 0, 0), this=field)
        heights = [(start, [v & 0xffff for v in struct.unpack('<%dI' % n, uc.mem_read(at, 4 * n))])
                   for _, start, at, n in vertices]
        gate = o.read_word(field + 0x340)
        return o.read_word(field + 0x5c), o.read_word(field + 0x64), int(gate != 0), heights, self.looks()

    def looks(self):
        """The cells by rows: a letter by the terrain, a capital for its second kind, * if
        nobody can stand there; equal ones in a row with their number."""
        data = bytes(self.uc.mem_read(self.cells, self.count * 0x1c))
        rows = []
        for offset, start, end in self.bounds:
            runs = []
            for y in range(start, end):
                at = (offset + y) * 0x1c
                terrain, flags, count = data[at], data[at + 1], struct.unpack_from('<I', data, at + 0xc)[0]
                letter = chr(ord('a') + (terrain & 0x1f))
                if terrain & 0x20:
                    letter = letter.upper()
                # 183a10 tells whether something is in the way of a newcomer.
                if flags & 4 or count and self.asks(0x183a10, (0,), this=self.cells + at):
                    letter += '*'
                if runs and runs[-1][0] == letter:
                    runs[-1][1] += 1
                else:
                    runs.append([letter, 1])
            rows.append(''.join(k + str(n) for k, n in runs))
        return rows


def made_up(rng):
    """A front wall with a gate, towers, houses and pavement behind it; some stick out."""
    front, gate = rng.randint(40, 50), rng.randint(36, 56)
    width = rng.choice([6, 8, 10, 12])

    def place(x, y):
        # One in five is not at the corner of a cell.
        aside = (0, 0) if rng.random() < 0.8 else (rng.randint(0, 15), rng.randint(0, 15))
        return 16 * x + aside[0], 16 * y + aside[1]
    parts = [(siege.GATE, (16 * front, 16 * gate), (2, width), 0, 1)]
    for side in (-1, 1):
        size = rng.choice([(2, 8), (3, 9), (4, 4), (2, 12), (3, 7)])
        y = gate - size[1] if side < 0 else gate + width
        parts.append((siege.WALL, place(front, y), size, 0, 1))
    for _ in range(rng.randint(0, 3)):
        size = rng.randint(5, 9)
        parts.append((siege.TOWER, place(rng.randint(20, front - size), rng.randint(25, 70)), (size, size), 90, 0))
    for _ in range(rng.randint(1, 5)):
        kind, blocks = rng.choice([(siege.WALL, 1), (siege.WALL, 1), (PAVEMENT, 0)])
        size = rng.choice([(4, 4), (3, 6), (6, 9), (8, 4), (5, 7)])
        parts.append((kind, place(rng.randint(8, front - size[0]), rng.randint(0, 95)), size, 0, blocks))
    rng.shuffle(parts)
    return rng.randint(1, 3), parts


def written(level, parts):
    return '{} | {}'.format(level, ' '.join('{},{},{},{},{},{},{}'.format(k, *at, *size, h, b) for k, at, size, h, b in parts))


def read(line):
    level, parts = line.split(' | ')
    parts = [list(map(int, p.split(','))) for p in parts.split()]
    return int(level), [(k, (x, y), (r, c), h, b) for k, x, y, r, c, h, b in parts]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--inputs', type=Path)
    parser.add_argument('--count', type=int, default=60)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(1615)
    castles = [made_up(rng) for _ in range(args.count)]
    if args.inputs:
        castles = [read(line) for line in args.inputs.read_text().splitlines()]
    # These stay in statics of the exe: before any field is made and forgotten.
    bench.cache = bench.alloc(0x40)
    bench.o.word(bench.cache + 4, 1000)
    names = ['name {} {} -> {}'.format(town, level, bench.layout_name(town, level) or '-')
             for town in range(TOWNS) for level in range(4)]
    bench.mark = bench.o.arena_next
    lines = ['# Buka 3.0 SHA-256 ' + siege.reference.SHA256,
             '# tools/testbench/castle_field.py; the ground before the castle is made by its ground_of',
             '# level | parts kind,x,y (1/16 of a cell),rows,columns,height,blocks',
             '#   -> first row of the front wall (+0x5c), row after it (+0x64), is there a gate',
             '#   heights of the ground by rows, start:two hex digits each',
             '#   cells by rows: letter a + terrain, a capital: second kind, *: nobody can stand there, how many',
             '# level: what is built (bits) -> how well fortified; name: kind of town, level -> its layout']
    lines += ['level {:x} -> {}'.format(built, bench.castle_level(built)) for built in
              [b << 3 for b in range(8)] + [rng.getrandbits(32) for _ in range(40)]] + names
    for level, parts in castles:
        inner, outer, gate, heights, cells = bench.prepare(level, parts)
        lines.append('field {} -> {} {} {} {} {}'.format(
            written(level, parts), inner, outer, gate,
            '/'.join('{}:{}'.format(s, ''.join('%02x' % h for h in row)) for s, row in heights), '/'.join(cells)))
    args.out.write_text('\n'.join(lines) + '\n')
    print(len(castles), 'castles,', len(names), 'names')


if __name__ == '__main__':
    main()
