#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the zones of armies on the adventure map.

Executes, whole, the function that marks the zone of one army (97b90,
decomp/monster_zones.md) for several armies one after another into the same marks, as the
game does. Its own code decides which tiles are neighbours, what blocks a step and where a
door is.

Fixture boundary: the map (tiles, rows, doors, armies standing there) is synthetic; the
place and the scouting of an army are supplied values, so is whether an object blocks a tile.
The lookup of the 16x16 sectors the marks lie in is replaced, since the real one would fill a
new sector with the armies of the whole map. The fog is off.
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

HEAP = 0x7000000
FINDER, MAP, LAYOUT, BODY = HEAP, HEAP + 0x1000, HEAP + 0x2000, HEAP + 0x2100
ROWS, ROW_TABLE, ROW_STARTS = HEAP + 0x2200, HEAP + 0x2300, HEAP + 0x2400
VIEW, MONSTER, VBTABLE = HEAP + 0x2600, HEAP + 0x2700, HEAP + 0x2900
PLACE_VTABLE, ARMY_VTABLE, PLACE_CODE = HEAP + 0x2a00, HEAP + 0x2b00, HEAP + 0x2c00
NO_TRANSITIONS, OBJECT, OBJECT_VTABLE = HEAP + 0x2d00, HEAP + 0x2e00, HEAP + 0x2e80
OBJECT_TABLE, OBJECT_LIST = HEAP + 0x2f00, HEAP + 0x2f10
TILES, SECTORS = HEAP + 0x4000, HEAP + 0x10000
TILE, CELL, SECTOR = 0x44, 0x3c, 0xc + 256 * 0x3c
SIZE = 14
WATER, GRASS = 0, 1
# the view that writes where zones really are
REAL_ZONES = 0x978fc8


class Original(reference.Original):
    def service(self, uc, address, size, user):
        if address == 0x8ed444:  # dynamic_cast to an army: only picks among several objects
            uc.reg_write(UC_X86_REG_EAX, 0)
            sp = uc.reg_read(UC_X86_REG_ESP)
            uc.reg_write(UC_X86_REG_EIP, self.read_word(sp))
            uc.reg_write(UC_X86_REG_ESP, sp + 4)
        else:
            super().service(uc, address, size, user)


class Bench:
    def __init__(self, exe):
        self.o = o = Original(exe)
        o.uc.mem_map(HEAP, 0x30000)
        o.uc.hook_add(UC_HOOK_CODE, self.sector, begin=0x4976f0, end=0x4976f0)
        # atexit: the statics of the functions called here live as long as the process
        o.uc.hook_add(UC_HOOK_CODE, self.nothing, begin=0x8ed013, end=0x8ed013)
        o.uc.mem_write(0xa75da0, b'\0')  # the switch of the fog: every tile is explored
        o.word(FINDER + 0x24, MAP)
        # a square map: the first number is the tile before its column 0
        o.word(MAP + 0x2ec, SIZE)
        o.word(MAP + 4, LAYOUT)
        o.word(MAP + 0x2f4, SIZE * SIZE)
        o.word(MAP + 0x300, ROW_TABLE)
        o.word(MAP + 0x304, 1)
        o.word(MAP + 0x30c, TILES)
        o.word(MAP + 0x5fc, OBJECT_TABLE)
        o.word(LAYOUT + 8, BODY)
        o.word(BODY + 4, SIZE)
        o.word(BODY + 8, 1)
        o.word(BODY + 0x18, ROWS)
        o.word(ROW_TABLE + 8, ROW_STARTS)
        for row in range(SIZE):
            o.uc.mem_write(ROWS + 8 * row, struct.pack('<ii', 0, SIZE))
            o.uc.mem_write(ROW_STARTS + 12 * row, struct.pack('<iii', row * SIZE, 0, SIZE))
        o.word(VIEW, REAL_ZONES)
        o.word(MONSTER + 4, VBTABLE)
        o.word(VBTABLE + 8, 0x40)
        o.word(MONSTER + 0x44, PLACE_VTABLE)
        o.word(PLACE_VTABLE + 0x28, PLACE_CODE)
        o.word(MONSTER + 0xc, ARMY_VTABLE)
        # one object for all: it blocks its tile, and its door lets everybody in
        o.word(OBJECT, OBJECT_VTABLE)
        o.word(OBJECT_VTABLE + 0x18, o.accessor(0, 1, pop=8))
        o.word(OBJECT_VTABLE + 0x4c, o.accessor(1, 1, pop=4))
        o.word(OBJECT_TABLE, OBJECT)
        o.word(OBJECT_LIST, 0)
        o.call(0x305880, ())
        table = 0xabacf8
        self.directions = [struct.unpack('<ii', o.uc.mem_read(table + 8 * i, 8)) for i in range(8)]

    def nothing(self, uc, *_):
        sp = uc.reg_read(UC_X86_REG_ESP)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4)

    def sector(self, uc, *_):
        sp = uc.reg_read(UC_X86_REG_ESP)
        point = self.o.read_word(sp + 4)
        row, col = struct.unpack('<ii', uc.mem_read(point, 8))
        uc.reg_write(UC_X86_REG_EAX, SECTORS + SECTOR * (row // 16 * 2 + col // 16))
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4 + 8)

    def mark(self, rows, doors, monsters, stealth):
        """The marks after the armies (row, col, scouting) were gone through."""
        o = self.o
        o.uc.mem_write(TILES, bytes(TILE * SIZE * SIZE))
        o.uc.mem_write(SECTORS, bytes(SECTOR * 4))
        for row, line in enumerate(rows):
            for col, letter in enumerate(line):
                tile = TILES + TILE * (row * SIZE + col)
                o.word(tile, WATER if letter == '~' else GRASS)
                o.word(tile + 4, NO_TRANSITIONS)
                o.uc.mem_write(tile + 0x14, bytes([letter == '#']))
                if letter in 'oA':  # an object, or an army that stands there
                    o.word(tile + 0x28, OBJECT_LIST)
                    o.word(tile + 0x2c, OBJECT_LIST + 4)
                if letter == 'A':
                    # an army is attacked from everywhere: all four edges are doors
                    for at in ((0, 0), (1, 0), (0, 1)):
                        self.edge(row + at[0], col + at[1], 0x1f if at[0] else 0x1a)
                    self.edge(row, col, 0x1f)
        for row, col in doors:  # from below into the object at (row, col)
            self.edge(row + 1, col, 0x1f)
        for row, col, scouting in monsters:
            # the point goes to where the argument points: mov eax,[esp+4]; mov dword
            # [eax+n],value for the four numbers; ret 4
            code = b'\x8b\x44\x24\x04'
            for i, value in enumerate((row, col, 0, 0)):
                code += b'\xc7\x40' + bytes([4 * i]) + struct.pack('<i', value)
            o.uc.mem_write(PLACE_CODE, code + b'\xc2\x04\x00')
            o.uc.ctl_remove_cache(PLACE_CODE, PLACE_CODE + 64)
            o.word(ARMY_VTABLE + 0x24, o.accessor(2, scouting & 0xffffffff, pop=0))
            o.arena_next = reference.ARENA
            o.call(0x97b90, (MONSTER, VIEW, stealth & 0xffffffff), this=FINDER)
        marks = []
        for row in range(SIZE):
            for col in range(SIZE):
                sector = SECTORS + SECTOR * (row // 16 * 2 + col // 16)
                word = o.read_word(sector + 0xc + CELL * (row % 16 * 16 + col % 16))
                if word & 0x100:
                    distance = word >> 14 & 0x1f
                    toward = word >> 9 & 7 if distance else 0
                    marks.append((row, col, toward, distance, word >> 19 & 1))
        return marks

    def edge(self, row, col, offset):
        if row < SIZE and col < SIZE:
            self.o.uc.mem_write(TILES + TILE * (row * SIZE + col) + offset, b'\x01')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=300)
    args = parser.parse_args()
    bench = Bench(args.exe)
    print('directions (row, column):', bench.directions)
    rng = random.Random(83)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# 97b90 for each army (row col scouting) on a map of {0} by {0}: . grass, ~ water,'.format(SIZE),
             '# # blocked, o blocked with a door at its lower side, A somebody else\'s army',
             '# stealth of the walker | armies; ... | rows of the map -> marks: row col',
             '# direction distance passable; ...']
    for n in range(args.count):
        blocked = rng.choice((0, 0.1, 0.25, 0.4))
        water = rng.choice((0, 0, 0.2))
        rows = [[rng.choices('.~#oA', (1 - blocked - water, water, blocked * .6, blocked * .25, blocked * .15))[0]
                 for _ in range(SIZE)] for _ in range(SIZE)]
        monsters = []
        while len(monsters) < rng.choice((1, 1, 2, 3)):
            # near one another, so that zones overlap
            row, col = (rng.randrange(4, 10), rng.randrange(4, 10)) if n % 5 else (rng.randrange(SIZE), rng.randrange(SIZE))
            if all((row, col) != m[:2] for m in monsters):
                rows[row][col] = 'A'
                monsters.append((row, col, rng.randint(-1, 4)))
        # two tiles share the edge between them, so an army's doors would open a neighbour's side
        for r in range(SIZE):
            for c in range(SIZE):
                beside = [rows[i][j] for i, j in ((r - 1, c), (r + 1, c), (r, c - 1), (r, c + 1))
                          if 0 <= i < SIZE and 0 <= j < SIZE]
                if rows[r][c] == 'o' and 'A' in beside:
                    rows[r][c] = '#'
        stealth = rng.choice((-1, -1, -1, rng.randint(0, 4)))
        doors = [(r, c) for r in range(SIZE) for c in range(SIZE) if rows[r][c] == 'o']
        marks = bench.mark(rows, doors, monsters, stealth)
        lines.append('{} | {} | {} -> {}'.format(
            stealth, '; '.join(' '.join(map(str, m)) for m in monsters), ' '.join(''.join(r) for r in rows),
            '; '.join(' '.join(map(str, m)) for m in marks)))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe fixtures of monster zones'.format(args.count))


if __name__ == '__main__':
    main()
