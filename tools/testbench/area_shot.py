#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for aiming an area shot and for whom it hits.

Executes 1710d0 whole (may the shot fall on a cell, the near side of the unit under the
mouse 1f55d0, the line of fire 16fe00 through 1704b0, "is an enemy hit", the distance
penalty) and 176790 / 176870 (the circle by the creature's number, who is in it), with
their calls: the edge distance 1f40f0, the x87 square root and __ftol, the cells'
get_creature, the std::list code. Fixture boundaries, plain lookups in supplied data: the
creatures' virtual accessors, "is friendly" (ccf0), the height of the ground (0). No
obstacles and no castle here. See decomp/area_shot.md.

usage: .venv/bin/python tools/testbench/area_shot.py --exe bin/heroes4.exe \
           --out crates/h4-rules/tests/area_shot_vectors.tsv
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('strikes', Path(__file__).with_name('area_strike.py'))
strikes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(strikes)
zones, reference, BASE = strikes.zones, strikes.reference, strikes.BASE

LIST = strikes.HEAP + 0xbf000
HERO, CYCLOPS, GARGANTUAN, CATAPULT, ORC = -1, 0x0d, 0x45, 0x47, 0x30
SHORT_RANGE, LONG_RANGE = 0x3c, 0x24
HEIGHT = 0x163100  # the height of the ground


class Bench(strikes.Bench):
    def __init__(self, exe, height):
        super().__init__(exe)
        self.boundary(BASE + height, lambda uc, sp: 0, 4)

    def run(self, world):
        o, uc = self.o, self.uc
        self.sides = [c['side'] for c in world['creatures']]
        self.build(world)
        self.occupy(world)
        o.word(0x6a1bf8 + BASE, 8)
        o.word(0x6a1bfc + BASE, 8)
        shooter = self.objects[0]
        for i, (obj, c) in enumerate(zip(self.objects, world['creatures'])):
            code = zones.CODE + 0x400 * i
            stats = o.read_word(obj + 0x98)
            o.word(stats + 0x74, self.stub_value(code + 0x300, c['side']))
            o.word(stats + 0x1c, self.stub_value(code + 0x310, world['kind'] & 0xffffffff))
            o.word(obj + 0xa18, zones.FIELD)
        # The battlefield's list of everybody.
        ring = [LIST + 16 * k for k in range(len(self.objects) + 1)]
        for k, at in enumerate(ring):
            o.word(at, ring[(k + 1) % len(ring)])
            o.word(at + 4, ring[k - 1])
        for at, obj in zip(ring[1:], self.objects):
            o.word(at + 8, obj)
        o.word(zones.FIELD + 0xd4, LIST)
        o.word(zones.FIELD + 0x60, 0)
        o.word(zones.FIELD + 0x28, shooter)

        cell, out = LIST + 0x400, LIST + 0x500
        uc.mem_write(cell, struct.pack('<ii', *world['cell']))
        under = world['under']
        penalty = int(o.call(0x1710d0, (0 if under is None else self.objects[under], cell, 0), this=zones.FIELD))
        at = struct.unpack('<ii', uc.mem_read(cell, 8)) if penalty else None
        # Whom it hits where it was meant to fall, aimed or not.
        uc.mem_write(cell, struct.pack('<iii', world['cell'][0] * 16 + 8, world['cell'][1] * 16 + 8, 0))
        o.call(0x176790, (out, cell, shooter), this=zones.FIELD)
        return at, penalty, self.members(out, 0)


def scenario(rng, masks):
    world = strikes.scenario(rng, masks)
    world['kind'] = rng.choice([HERO, CYCLOPS, GARGANTUAN, CATAPULT, CATAPULT, ORC])
    me = world['creatures'][0]
    me['abilities'] = rng.choice([[], [], [SHORT_RANGE], [LONG_RANGE]])
    rows = world['rows']
    if rng.random() < 0.6:
        c = rng.choice(world['creatures'][1:])
        i, j = rng.choice(sorted(masks[c['size']]))
        world['cell'] = (c['x'] + i, c['y'] + j)
    else:
        x = rng.randrange(len(rows))
        world['cell'] = (x, rng.randrange(*rows[x]))
    x, y = world['cell']
    world['under'] = next((i for i, c in enumerate(world['creatures'])
                           if c['alive'] and (x - c['x'], y - c['y']) in masks[c['size']]), None)
    return world


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=600)
    parser.add_argument('--height', type=lambda t: int(t, 16), default=HEIGHT, help=argparse.SUPPRESS)
    args = parser.parse_args()
    bench = Bench(args.exe, args.height)
    rng = random.Random(209)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# kind rows creatures cell -> where it falls, penalty, whom a shot at the cell itself hits',
             '# kind: the shooter\'s creature number (creature 0), -1 a hero; the rest as in area_strike']
    aimed = moved = 0
    for _ in range(args.count):
        world = scenario(rng, bench.masks)
        at, penalty, hit = bench.run(world)
        aimed += at is not None
        moved += at is not None and at != world['cell']
        body = strikes.encode(world)
        lines.append('{} {}:{} -> {} {} {}'.format(
            body, *world['cell'], '{}:{}'.format(*at) if at else '-', penalty, ','.join(map(str, hit)) or '-'))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} shots, {} can be made, {} of them on the near side of the unit'.format(args.count, aimed, moved))


if __name__ == '__main__':
    main()
