#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the ground of an ordinary battlefield (22bae0).

Runs 22bae0 from its start to 22c08c, where the drawing begins: the point of the map the
field is centered on (22c780), the terrain weights around a point (22c480), the ground of
each 2x2 block (22c320), the second kinds, the river (22d2e0, 22d050, 22c240) and the vertex
heights (22ca00), all on the exe's own combat random numbers (2031b0, 203280) and its own
t_battlefield_terrain_map (185300 with the row layout 34db60).

Fixture boundaries (not executed): the adventure map is a fixture answering the range check
60a0 from its fields and the virtual tile getter +0x30 through a hook; preset loading
(22aa80) does nothing (no presets are asked for); the metatile picture layout (396060) and
the global random numbers (4ed0af) of the constructor are skipped; the direction offsets
(305860) are supplied.

A line of the output: seed siege bridge row col, the map's rows and the field's rows, each
`start:tiles`, joined by `/`. A tile is a letter, `a` + terrain id; upper case = second kind.
Then the vertex heights, rows of `start:heights`, two hex digits each.
See decomp/battle_ground.md.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

BASE = reference.BASE
BIG_ARENA, BIG_ARENA_SIZE = 0x10000000, 0x20000000
DRAWING = BASE + 0x22c08c
# (row, column) offsets of the eight directions, as 3054b0 stores them.
OFFSETS = [(-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1)]
# Terrains of the map by how often a scenario has them; water, rivers, lava rivers, ice
# rivers and magic grounds take their own branches.
COMMON = [1, 2, 3, 4, 5, 6, 7, 8]
RARE = [0, 9, 10, 11, 12, 15, 17, 18]


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.uc = self.o.uc
        # 34db60 caches the row layouts in statics, so memory is never reused.
        self.uc.mem_map(BIG_ARENA, BIG_ARENA_SIZE)
        reference.ARENA, reference.ARENA_SIZE = BIG_ARENA, BIG_ARENA_SIZE
        self.o.arena_next = BIG_ARENA
        self.directions = self.alloc(64)
        self.uc.mem_write(self.directions, b''.join(struct.pack('<ii', *d) for d in OFFSETS))
        self.tile_word = self.alloc(4)
        hooks = {
            0x40e6e0: lambda sp: self.ret(sp, self.map, 0),
            0x22aa80: lambda sp: self.ret(sp, 0, 0),
            0x305860: lambda sp: self.ret(sp, self.directions + 8 * self.o.read_word(sp + 4), 0),
            0x396060: lambda sp: self.ret(sp, 0, 8),
            0x4ed0af: lambda sp: self.ret(sp, 1, 0),
            0x4ed013: lambda sp: self.ret(sp, 0, 0),  # atexit of lazy statics
        }
        for rva, handler in hooks.items():
            self.hook(BASE + rva, handler)
        getter = self.alloc(16)
        self.hook(getter, self.tile)
        self.vtable = self.alloc(0x40)
        self.o.word(self.vtable + 0x30, getter)
        # The rest of 22bae0 only draws: leave through the exe's own way out of `call`.
        self.hook(DRAWING, lambda sp: self.uc.emu_stop())

    def hook(self, address, handler):
        def run(uc, at, size, _):
            handler(uc.reg_read(UC_X86_REG_ESP))
        self.uc.hook_add(UC_HOOK_CODE, run, begin=address, end=address)

    def alloc(self, size):
        result = self.o.arena_next
        self.o.arena_next += (size + 15) & ~15
        self.uc.mem_write(result, bytes(size))
        return result

    def ret(self, sp, value, pop):
        self.uc.reg_write(UC_X86_REG_EAX, value)
        self.uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        self.uc.reg_write(UC_X86_REG_ESP, sp + 4 + pop)

    def tile(self, sp):
        row, col, level = (self.o.read_word(sp + 4 * i) for i in (1, 2, 3))
        start, tiles = self.rows[row]
        self.o.word(self.tile_word, tiles[col - start])
        self.ret(sp, self.tile_word, 12)

    def adventure_map(self, rows):
        """The fields 60a0 and 49fe0 read: M+4 -> +8 -> {+4 rows, +8 levels, +0x18 bounds};
        M+0x2ec: {+8 tiles per level, +0x14 -> +8 row table, +0x20 tiles of 0x44 bytes}."""
        self.rows = rows
        m, middle, inner = self.alloc(0x400), self.alloc(0x20), self.alloc(0x40)
        bounds, table = self.alloc(8 * len(rows)), self.alloc(12 * len(rows))
        offset = 0
        cells = self.alloc(0x44 * sum(len(t) for _, t in rows))
        for r, (start, tiles) in enumerate(rows):
            self.uc.mem_write(bounds + 8 * r, struct.pack('<ii', start, start + len(tiles)))
            self.uc.mem_write(table + 12 * r, struct.pack('<iii', offset - start, start, start + len(tiles)))
            for t in tiles:
                self.o.word(cells + 0x44 * offset, t)
                offset += 1
        self.o.word(m, self.vtable)
        self.o.word(m + 4, middle)
        self.o.word(middle + 8, inner)
        self.o.word(inner + 4, len(rows))
        self.o.word(inner + 8, 1)
        self.o.word(inner + 0x18, bounds)
        holder = self.alloc(0x10)
        self.o.word(holder + 8, table)
        self.o.word(m + 0x2ec + 8, offset)
        self.o.word(m + 0x2ec + 0x14, holder)
        self.o.word(m + 0x2ec + 0x20, cells)
        return m

    def run(self, rows, at, seed, siege, bridge):
        o = self.o
        self.map = self.adventure_map(rows)
        impl = self.alloc(0x100)
        o.call(0x185300, this=impl)
        ground, context, window = self.alloc(0x10), self.alloc(0x100), self.alloc(0x200)
        o.word(ground + 8, impl)
        self.uc.mem_write(context + 0x14, struct.pack('<iiii', at[0], at[1], 0, bridge))
        o.word(window + 0x140, context)
        o.word(window + 0x194, ground)
        o.word(0xaa1c30, 0)  # shared std::map nil; the constructor initializes it
        o.word(0xaa1c2c, 0)
        self.start(0x22bae0, (0, siege, 0xffffffff, 0xffffffff, seed), window)
        table = o.read_word(o.read_word(impl + 0x18) + 8)
        tiles = o.read_word(impl + 0x24)
        field = []
        for r in range(o.read_word(impl + 4)):
            offset, start, end = struct.unpack('<iii', self.uc.mem_read(table + 12 * r, 12))
            field.append((start, [o.read_word(tiles + 8 * (offset + c)) & 0x3f for c in range(start, end)]))
        return field, self.vertices(impl)

    def vertices(self, impl):
        """Vertex heights by row: a second grid of the same kind at +0x30, 4 bytes a vertex."""
        o, grid = self.o, impl + 0x30
        table = o.read_word(o.read_word(grid + 0x14) + 8)
        heights = []
        for r in range(o.read_word(grid)):
            offset, start, end = struct.unpack('<iii', self.uc.mem_read(table + 12 * r, 12))
            data = self.uc.mem_read(o.read_word(grid + 0x20) + 4 * (offset + start), 4 * (end - start))
            heights.append((start, list(struct.unpack('<%dH' % (2 * (end - start)), data))[::2]))
        return heights

    def start(self, rva, args, this):
        """Like `call`, but the function is left at DRAWING instead of its return."""
        from unicorn.x86_const import UC_X86_REG_ECX
        sp = reference.STACK + 0xf000 - 4 * (len(args) + 1)
        self.uc.mem_write(sp, struct.pack('<%dI' % (len(args) + 1), reference.STOP, *args))
        self.uc.reg_write(UC_X86_REG_ESP, sp)
        self.uc.reg_write(UC_X86_REG_ECX, this)
        self.o.word(0, 0xffffffff)
        self.uc.emu_start(BASE + rva, reference.STOP)
        if self.uc.reg_read(UC_X86_REG_EIP) != DRAWING:
            raise RuntimeError('22bae0 did not reach the drawing')


def text(rows):
    def letter(tile):
        c = chr(ord('a') + (tile & 0x1f))
        return c.upper() if tile & 0x20 else c
    return '/'.join('%d:%s' % (start, ''.join(map(letter, tiles))) for start, tiles in rows)


def height_text(heights):
    return '/'.join('%d:%s' % (start, bytes(row).hex()) for start, row in heights)


def scenario(rng, i):
    """A small map with patches of ground, sometimes a river, and a place on it."""
    size = rng.choice([9, 12, 16])
    diamond = i % 3 == 0
    kinds = rng.sample(COMMON, rng.choice([1, 2, 3])) + ([rng.choice(RARE)] if rng.random() < 0.5 else [])
    seeds = [(rng.randrange(size), rng.randrange(size), rng.choice(kinds)) for _ in range(rng.choice([2, 4, 8]))]
    seeds.append((size // 2, size // 2, kinds[0]))  # some land there always is
    river = None
    if rng.random() < 0.4:
        river = (rng.choice([0, 9, 11]), rng.randrange(size), rng.random() < 0.5)
    rows = []
    for r in range(size):
        half = size // 2
        start, end = (abs(half - r) // 2, size - abs(half - r) // 2) if diamond else (0, size)
        tiles = []
        for c in range(start, end):
            t = min(seeds, key=lambda s: (s[0] - r) ** 2 + (s[1] - c) ** 2)[2]
            if river and (r if river[2] else c) == river[1]:
                t = river[0]
            tiles.append(t)
        rows.append((start, tiles))
    if not any(t in COMMON for _, tiles in rows for t in tiles):
        rows[0][1][0] = 1
    row = rng.randrange(size)
    if river and river[2] and rng.random() < 0.7:
        row = min(size - 1, max(0, river[1] + rng.choice([-1, 0, 1])))
    start, tiles = rows[row]
    col = start + rng.randrange(len(tiles))
    return rows, (row, col), rng.randrange(0x8000), int(rng.random() < 0.15), int(rng.random() < 0.15)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=60)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(202)
    lines = ['# tools/testbench/battle_ground.py: seed siege bridge row col map field heights']
    for i in range(args.count):
        rows, at, seed, siege, bridge = scenario(rng, i)
        field, heights = bench.run(rows, at, seed, siege, bridge)
        lines.append(' '.join(map(str, (seed, siege, bridge, *at, text(rows), text(field), height_text(heights)))))
    args.out.write_text('\n'.join(lines) + '\n')
    print(len(lines) - 1, 'scenarios')


if __name__ == '__main__':
    main()
