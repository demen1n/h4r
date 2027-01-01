#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the towers of a castle (decomp/siege.md).

Executed on a field with a tower, a wall and two creatures:
- which tower, if any, somebody at a place is in (1f60a0 with 177820 and 183910);
- getting into it: the exact place (1f6610, and 1f67b0 with 1f6670 and the move 163ec0) and the
  cells taken (163910, 163870);
- leaving it (1f6800) and moving away (163ec0);
- what somebody without abilities can do while in it and not before or after (1ed870);
- where others can stand meanwhile and after that (1651e0 with 183a10).

Replaced, because they only show things: the point on the screen (164b40), the height of the
ground (163100: flat), the order of drawing (163b00) and the cached maps of the field (10bf50:
there are none). The rest is in siege_field.py.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('siege_field', Path(__file__).with_name('siege_field.py'))
siege = importlib.util.module_from_spec(spec)
spec.loader.exec_module(siege)


class Bench(siege.SiegeBench):
    def __init__(self, exe):
        super().__init__(exe)
        self.hook(0x164b40, self.on_screen, pop=8)
        self.hook(0x163100, lambda this, arg: 0, pop=4)
        self.hook(0x163b00, lambda this, arg: 0, pop=4)
        self.hook(0x10bf50, lambda this, arg: 0, pop=0)

    def on_screen(self, this, arg):
        self.uc.mem_write(arg(1), bytes(8))
        return arg(1)

    def place_of(self, obj):
        return struct.unpack('<iii', self.uc.mem_read(obj + 0xc, 12))

    def abilities_in_tower(self):
        self.new_field(3)
        self.obstacle(siege.TOWER, (30, 40), 8, blocks=0, height=90)
        who = self.creature((32, 42), 4)

        def has():
            return [i for i in range(0x57) if self.asks(0x1ed870, (i,), this=who + 0x98)]
        before = has()
        self.call(0x1f67b0, this=who)
        inside = has()
        self.call(0x1f6800, this=who)
        if before or has():
            raise RuntimeError('abilities outside of the tower')
        return inside

    def run(self, tower, wall, unit, away, places):
        self.new_field(3)
        corner, size, height = tower
        made = self.obstacle(siege.TOWER, corner, size, blocks=0, height=height)
        self.obstacle(siege.WALL, *wall)
        at, unit_size = unit
        who = self.creature(at, unit_size)
        # Somebody who only asks; he stands far from everything.
        others = {s: self.creature((75, 51), s) for s in {s for _, s in places}}

        def free():
            return ''.join(str(self.asks(0x1651e0, (others[s] + 8, self.point(*p)), this=self.field)) for p, s in places)

        found = self.call(0x1f60a0, this=who)
        if found not in (0, made):
            raise RuntimeError('not the tower that was made')
        if found:
            exact = self.point(0, 0, 0)
            self.call(0x1f6610, (exact, made), this=who)
            self.call(0x1f67b0, this=who)
            if self.place_of(who) != struct.unpack('<iii', self.uc.mem_read(exact, 12)):
                raise RuntimeError('1f6610 and 1f6670 disagree')
            if not self.uc.mem_read(who + 0x9bc, 1)[0]:
                raise RuntimeError('not in the tower')
        inside = self.place_of(who)
        taken = free()
        if found:
            self.call(0x1f6800, this=who)
            if self.uc.mem_read(who + 0x9bc, 1)[0]:
                raise RuntimeError('still in the tower')
        self.call(0x163ec0, (who, self.point(away[0] * 16, away[1] * 16, 0)), this=self.field)
        return int(bool(found)), inside, [taken, free()]


def scenario(rng, on_field):
    size = rng.randint(5, 9)
    corner = rng.randint(28, 40), rng.randint(36, 56)
    wall_size = rng.randint(1, 4)
    # Beside the tower, on one of its four sides.
    along = rng.randint(-wall_size + 1, size - 1)
    wall = rng.choice([(corner[0] - wall_size, corner[1] + along), (corner[0] + size, corner[1] + along),
                       (corner[0] + along, corner[1] - wall_size), (corner[0] + along, corner[1] + size)])
    walled = {(wall[0] + i, wall[1] + j) for i in range(wall_size) for j in range(wall_size)}

    def near(s):
        while True:
            at = corner[0] + rng.randint(-s - 2, size + 2), corner[1] + rng.randint(-s - 2, size + 2)
            if not walled & {(at[0] + i, at[1] + j) for i in range(s) for j in range(s)}:
                return at
    # Nobody bigger than the tower gets a place in it in the game.
    unit_size = rng.randint(2, min(7, size))
    unit = near(unit_size), unit_size
    while not all(on_field(unit[0][0] + i, unit[0][1] + j) for i in range(unit_size) for j in range(unit_size)):
        unit = near(unit_size), unit_size
    away = corner[0] + rng.randint(14, 16), corner[1] + rng.randint(-6, 6)
    places = [(near(s), s) for s in (rng.randint(2, min(7, size)) for _ in range(14))]
    return (corner, size, rng.randint(0, 120)), (wall, wall_size), unit, away, places


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=400)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(223)
    lines = ['# Buka 3.0 SHA-256 ' + siege.reference.SHA256,
             '# tools/testbench/castle_towers.py; see its text for the functions',
             '# abilities: what somebody in a tower can do, t_creature_ability numbers',
             'abilities ' + ' '.join(map(str, bench.abilities_in_tower())),
             '# stand: tower x,y size height | wall x,y size | unit x,y size | goes away to x,y | places x,y,size of others',
             '#   -> in the tower, exact place and height | which places are free then, and after it went away']
    inside = 0
    for _ in range(args.count):
        world = scenario(rng, bench.on_field)
        tower, wall, unit, away, places = world
        found, exact, steps = bench.run(*world)
        inside += found
        lines.append('stand {},{} {} {} | {},{} {} | {},{} {} | {},{} | {} -> {} {},{},{} | {}'.format(
            *tower[0], *tower[1:], *wall[0], wall[1], *unit[0], unit[1], *away,
            ' '.join('{},{},{}'.format(*p, s) for p, s in places), found, *exact, ' '.join(steps)))
    args.out.write_text('\n'.join(lines) + '\n')
    print(args.count, 'scenarios,', inside, 'in the tower')


if __name__ == '__main__':
    main()
