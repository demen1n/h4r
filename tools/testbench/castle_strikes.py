#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the places to strike from in a siege (10c870): a target
or an attacker in a tower of the castle, and a gate, which is made of several parts.

Executes 10c870 whole, as attack_angles.py does for a target in the open field. Here the field
has real towers (type 0x23 in its cells); the exe itself puts the units into them (1f67b0) and
finds the tower of each (183910, 1f60a0). Supplied: the searched map of paths (by the formula
in `path_cell`, so that the vectors stay small), the lists of the target's parts (its virtual
+0x28) and its virtual +0x3c (yes for a gate).
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('castle_towers', Path(__file__).with_name('castle_towers.py'))
towers = importlib.util.module_from_spec(spec)
spec.loader.exec_module(towers)
siege = towers.siege

REACHED, OCCUPIED = 0x01, 0x04


def path_cell(x, y, start):
    """(flags, cost) of a cell of the searched map. The test has the same formula."""
    flags = (0 if (5 * x + 3 * y) % 17 == 0 else REACHED) | (OCCUPIED if (11 * x + 7 * y) % 9 == 0 else 0)
    far = max(abs(x - start[0]), abs(y - start[1]))
    return flags, 0 if far == 0 else 100 * far + (7 * x + 13 * y) % 50


class Bench(towers.Bench):
    def __init__(self, exe):
        super().__init__(exe)
        self.parts = []
        # The target's virtual +0x28 writes the list of its parts.
        self.list_parts = self.code_next
        self.uc.mem_write(self.list_parts, b'\x90' * 16)
        self.code_next += 16
        self.hook(self.list_parts - siege.BASE, self.write_parts, pop=4)
        self.nothing = self.answer(0)

    def write_parts(self, this, arg):
        o, out = self.o, arg(1)
        nodes = [self.list_head() for _ in range(len(self.parts) + 1)]
        for i, node in enumerate(nodes):
            o.word(node, nodes[(i + 1) % len(nodes)])
            o.word(node + 4, nodes[i - 1])
            if i:
                o.word(node + 8, self.parts[i - 1])
        o.word(out + 4, nodes[0])
        o.word(out + 8, len(self.parts))
        return out

    def finder(self, start):
        """A path finder that has searched already: its virtual 0 does nothing; map at +0x1c."""
        o, finder = self.o, self.alloc(0x100)
        vt = self.alloc(4)
        o.word(vt, self.nothing)
        o.word(finder, vt)
        self.uc.mem_write(finder + 0x1c, bytes(self.uc.mem_read(self.geometry, 0x18)))
        records = bytearray(self.count * 0x1c)
        for x, (offset, first, end) in enumerate(self.bounds):
            for y in range(first, end):
                flags, cost = path_cell(x, y, start)
                struct.pack_into('<HHIIiiii', records, (offset + y) * 0x1c, 100, 0, cost, flags, -1, -1, x, y)
        cells = self.alloc(len(records))
        self.uc.mem_write(cells, bytes(records))
        o.word(finder + 0x3c, cells)
        return finder

    def target(self, parts, gate, in_tower):
        """What is struck, as the list asks: +8 whether it is in a tower, +0x28, +0x3c."""
        o, target = self.o, self.alloc(0x300)
        vt, base, effects = target + 0x100, target + 0x180, target + 0x200
        for slot in range(0, 0x80, 4):
            o.word(vt + slot, self.nothing)
        o.word(vt + 0x28, self.list_parts)
        o.word(vt + 0x3c, self.answer(gate))
        o.word(target, vt)
        o.word(target + 4, base)
        o.word(base + 4, 0x80)
        o.word(target + 0x84, effects)
        o.word(effects + 8, self.asked(()))
        self.uc.mem_write(target + 8, bytes([in_tower]))
        self.parts = parts
        return target

    def strike_places(self, attacker, long_weapon, movement, place, target):
        o = self.o
        o.word(attacker + 0x1100 + 0x18, self.answer(movement))
        cache, out = self.alloc(0x200), self.alloc(16)
        o.word(cache + 0x108, self.field)
        self.call(0x10c870, (attacker, target, self.finder(place), out), this=cache)
        begin, end = o.read_word(out + 4), o.read_word(out + 8)
        entries = [struct.unpack('<5i', self.uc.mem_read(at, 20)) for at in range(begin, end, 20)] if begin else []
        return ';'.join(':'.join(map(str, e)) for e in entries) or '-'

    def stands(self, place, size, long_weapon):
        """A unit on the field, in the tower that is there; whether it is in one."""
        who = self.creature(place, size, abilities=(0x25,) if long_weapon else ())
        found = self.call(0x1f60a0, this=who)
        if found:
            self.call(0x1f67b0, this=who)
        return who, int(bool(found))


def units(bench, rng):
    bench.new_field(3)
    own, other = rng.choice([(1, 0), (0, 1), (1, 1)])
    size = rng.randint(6, 9)
    own_size, other_size = rng.randint(2, size - 2), rng.randint(2, size - 2)
    first = rng.randint(30, 40), rng.randint(40, 52)
    gap = rng.randint(0, 4)
    along = rng.randint(-9, 9)
    second = rng.choice([(first[0] + size + gap, first[1] + along), (first[0] + along, first[1] + size + gap)])
    # A castle is never at the edge of the field: the exe would fail with the middle outside.
    if not all(bench.on_field(c[0] + i, c[1] + j) for c in (first, second) for i in (0, size) for j in (0, size)):
        return units(bench, rng)
    made = []
    for is_in, corner in ((own, first), (other, second)):
        if is_in:
            bench.obstacle(siege.TOWER, corner, size, blocks=0)
            made.append('{},{},{}'.format(*corner, size))
        else:
            made.append('-')
    long_weapon, movement = rng.randint(0, 1), rng.choice([200, 400, 1000, 2400])
    # Over the middle of the tower, a little aside.
    first, second = ((c[0] + 1 + rng.randint(0, 1), c[1] + 1 + rng.randint(0, 1)) for c in (first, second))
    attacker, is_in = bench.stands(first, own_size, long_weapon)
    target, other_in = bench.stands(second, other_size, 0)
    if (is_in, other_in) != (own, other):
        raise RuntimeError('not in the tower')
    place = struct.unpack('<ii', bench.uc.mem_read(attacker + 0xc, 8))
    start = place[0] >> 4, place[1] >> 4
    entries = bench.strike_places(attacker, long_weapon, movement, start, bench.target([target], 0, other))
    return 'unit {} {} {},{},{} {},{},{} {} {} -> {}'.format(
        *made, *first, own_size, *second, other_size, long_weapon, movement, entries)


def gate(bench, rng):
    bench.new_field(3)
    width = rng.choice([8, 10, 12, 14])
    corner = rng.randint(40, 50), rng.randint(38, 52)
    pieces = [bench.obstacle(siege.GATE, (corner[0], corner[1] + i), 2) for i in range(0, width, 2)]
    size, long_weapon, movement = rng.randint(2, 7), rng.randint(0, 1), rng.choice([200, 400, 1000, 2400])
    place = corner[0] + 3 + rng.randint(0, 12), corner[1] + rng.randint(-8, width + 3)
    attacker, _ = bench.stands(place, size, long_weapon)
    entries = bench.strike_places(attacker, long_weapon, movement, place, bench.target(pieces, 1, 0))
    return 'gate {},{},{} {},{},{} {} {} -> {}'.format(*corner, width, *place, size, long_weapon, movement, entries)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=200)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(224)
    lines = ['# Buka 3.0 SHA-256 ' + siege.reference.SHA256,
             '# tools/testbench/castle_strikes.py; the searched map is made by its path_cell',
             "# unit: the attacker's tower x,y,size (- for none), the target's | attacker x,y,size, target x,y,size,",
             '#   long weapon, movement -> places angle:x:y:distance:cost',
             '# gate: x,y,width, attacker x,y,size, long weapon, movement -> places']
    lines += [kind(bench, rng) for kind in (units, gate) for _ in range(args.count)]
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} lists, {} empty'.format(2 * args.count, sum(line.endswith('-> -') for line in lines)))


if __name__ == '__main__':
    main()
