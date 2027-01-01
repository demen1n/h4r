#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the gate of a castle (decomp/siege.md).

The gate is a real object of the exe: its constructor (1bfa60 with 155ff0) fills it in and its
own virtual tables answer. Executed on it:
- `hits`: blow after blow, the damage is added (155ca0 with 156300) and applied (1bfb70);
- `damage`: what becomes of a base damage that falls on the gate, through a wall or not
  (1edf30 with 17b8f0, the gate's abilities 155c90 and its defense);
- `middle`: which of its pieces is the one that is struck (156630);
- `scene`: on a field with creatures, the opening for somebody on its way (16bad0 up to its
  choice, 16c270, 177a60), the cells of the open gate (1c0530, 1779c0), whether it is open and
  somebody in it (177990, 1c0570, 1778c0), and closing (177af0);
- `line`: whether a blow from a point to the gate's middle goes through a wall (1701f0).

Replaced, because they only show things: the picture of a gate (2377f0, 237940, and for the next
look 1bfd40 and 1c0380, whose argument, the look, is recorded), its animation and sound (1c0090,
recorded; the frame that tells an open gate is set by the bench), messages (31d190, 166980) and
their priorities (1d46f0, 1d46e0), loading the walker's animation (1d5390, 4410d0), registering
the gate as a target (177c30). 16bad0 is left where the walk or the flight begins, or right after
the gate has been opened. The attacker's numbers and everything in siege_field.py are supplied.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('siege_field', Path(__file__).with_name('siege_field.py'))
siege = importlib.util.module_from_spec(spec)
spec.loader.exec_module(siege)
reference = siege.reference

OPENS, CLOSES, FALLS = 1, 2, 3
FRAMES = 8
TELEPORTS, FLIES = 0x4a, 0x19


class Bench(siege.SiegeBench):
    def __init__(self, exe):
        super().__init__(exe)
        self.hook(0x2377f0, lambda this, arg: this, pop=4)
        self.hook(0x237940, lambda this, arg: 0, pop=8)
        self.hook(0x177c30, lambda this, arg: 0, pop=4)
        self.hook(0x1d46f0, lambda this, arg: 0, pop=0)
        self.hook(0x1d46e0, lambda this, arg: 0, pop=0)
        self.hook(0x31d190, self.no_message, pop=0)
        self.hook(0x166980, lambda this, arg: 0, pop=16)
        self.hook(0x1bfd40, self.next_look, pop=0)
        self.hook(0x1c0380, lambda this, arg: 0, pop=4)
        self.hook(0x1c0090, self.moves, pop=12)
        self.hook(0x1d5390, self.nothing_loaded, pop=12)
        self.hook(0x4410d0, lambda this, arg: 0, pop=4)
        self.hook(0x10bf50, lambda this, arg: 0, pop=0)
        # fld1; ret: the scale of the pictures.
        self.uc.mem_write(siege.BASE + 0x164b20, b'\xd9\xe8\xc3')
        self.leave_at(0x16bc0f, 'opens')
        self.leave_at(0x16bf34, 'opens')
        self.leave_at(0x16bf63, 'goes')
        self.leave_at(0x16c026, 'goes')
        self.looks, self.moved = [], []

    def no_message(self, this, arg):
        self.uc.mem_write(arg(1), bytes(16))
        return arg(1)

    def next_look(self, this, arg):
        self.looks.append(arg(4))
        self.uc.mem_write(arg(1), bytes(16))
        return arg(1)

    def moves(self, this, arg):
        self.moved.append(arg(2))
        self.shown(this, arg(2) == OPENS)
        return 0

    def nothing_loaded(self, this, arg):
        self.uc.mem_write(arg(1), bytes(16))
        return arg(1)

    def gate(self, corner, width, lost=0):
        """A new gate of pieces 2x2; its cells are not touched."""
        o = self.o
        gate = self.alloc(0x100)
        self.call(0x1bfa60, (self.field, 0, 0, 1), this=gate)
        picture, sequence, holder = self.alloc(0x40), self.alloc(0x40), self.alloc(0x10)
        o.word(gate + 0x54, picture)
        self.uc.mem_write(picture, struct.pack('<ii', 2, width))
        o.word(picture + 0xc, holder)
        o.word(holder, sequence)
        # A vector of 8 bytes a frame.
        o.word(sequence + 0xc + 4, 0x1000)
        o.word(sequence + 0xc + 8, 0x1000 + 8 * FRAMES)
        self.uc.mem_write(gate + 0xa0, struct.pack('<iii', corner[0] * 16, corner[1] * 16, 0))
        o.word(self.lost_at(gate), lost)
        o.word(self.field + 0x340, gate + 0x28)
        self.pieces = [(corner[0], corner[1] + 2 * i) for i in range(width // 2)]
        return gate

    def stand(self, gate):
        """Put the pieces of the gate into the cells of the field."""
        pieces = [self.obstacle(siege.GATE, at, 2) for at in self.pieces]
        vector = self.alloc(4 * len(pieces))
        self.uc.mem_write(vector, struct.pack('<%dI' % len(pieces), *pieces))
        for i, value in enumerate((vector, vector + 4 * len(pieces), vector + 4 * len(pieces))):
            self.o.word(gate + 0x7c + 4 * i, value)
        self.shown(gate, False)
        return pieces

    def shown(self, gate, is_open):
        # 1c0570 asks the first piece whether its last frame is shown.
        first = self.o.read_word(gate + 0x7c)
        if first:
            self.o.word(self.o.read_word(first) + 0x80, FRAMES - 1 if is_open else 0)

    def lost_at(self, gate):
        virtual = self.o.read_word(gate + 4)
        return gate + self.o.read_word(virtual + 4) + 8

    # --- the scenarios ----------------------------------------------------
    def hits(self, level, blows):
        self.new_field(level)
        gate = self.gate((48, 46), 10)
        text = self.point(0, 0, 0, 0, 0, 0)
        steps = []
        for damage in blows:
            self.looks, self.moved = [], []
            added = self.call(0x155ca0, (damage, 0, 0, 0, text), this=gate)
            self.call(0x1bfb70, (self.field,), this=gate)
            if self.o.read_word(gate + 0xc):
                raise RuntimeError('damage is left pending')
            lost = self.o.read_word(self.lost_at(gate))
            steps.append('{}:{}:{}:{}:{}'.format(damage, added, lost, ''.join(map(str, self.looks)) or '-',
                                                 ''.join(map(str, self.moved)) or '-'))
        return self.o.read_word(gate + 0x8c), ' '.join(steps)

    def damage(self, level, base, offense, school, abilities, wall):
        self.new_field(level)
        gate = self.gate((48, 46), 10)
        attacker = (base, offense, 1, 1, 1, school, ','.join(map(str, abilities)) or '-', '-', 0, 0, '0', 0, 0, wall, level)
        self.o.modify(attacker, setup_only=True)
        result = self.call(0x1edf30, (base, gate, 0, 0, wall), this=reference.CREATURE)
        return struct.unpack('<i', struct.pack('<I', result))[0]

    def middle(self, corner, width):
        self.new_field(1)
        gate = self.gate(corner, width)
        pieces = self.stand(gate)
        # 156630 belongs to the base at +0x28.
        self.call(0x156630, (self.field, self.point(corner[0] * 16, corner[1] * 16, 0)), this=gate + 0x28)
        return pieces.index(self.o.read_word(gate + 0x88))

    def flagged(self):
        return self.cells_with(lambda terrain, flags: flags & 0x40)

    def scene(self, level, corner, width, lost, is_open, creatures, mover, walks, path):
        self.new_field(level)
        gate = self.gate(corner, width, lost)
        self.stand(gate)
        if is_open:
            self.shown(gate, True)
            self.call(0x1779c0, (1,), this=self.field)
        made = [self.creature(at, size, alive) for at, size, alive in creatures]
        before = self.asks(0x177990, this=self.field), self.asks(0x1778c0, this=self.field)
        # The path: 0x24 bytes a point, its place at +0x1c.
        points = self.alloc(0x24 * len(path))
        for i, at in enumerate(path):
            self.uc.mem_write(points + 0x24 * i + 0x1c, struct.pack('<ii', *at))
        vector = self.point(0, points, points + 0x24 * len(path), points + 0x24 * len(path))
        who = self.creature((20, 51), mover, 1, () if walks else (FLIES,))
        self.moved = []
        choice = self.call(0x16bad0, (who, vector, path[-1][0], path[-1][1], 0, 0), this=self.field)
        if self.moved != ([OPENS] if choice == 'opens' else []):
            raise RuntimeError('{} but {}'.format(choice, self.moved))
        flagged = self.flagged()
        after = self.asks(0x177990, this=self.field), self.asks(0x1778c0, this=self.field)
        self.moved = []
        self.call(0x177af0, this=self.field)
        if self.moved not in ([], [CLOSES]):
            raise RuntimeError('unexpected animation {}'.format(self.moved))
        return before, choice, flagged, after, 'closes' if self.moved else 'stays', len(self.flagged()), made

    def line(self, level, corner, width, is_open, start):
        self.new_field(level)
        gate = self.gate(corner, width)
        pieces = self.stand(gate)
        for y in range(corner[1] - 2 * 8, corner[1] + width + 2 * 8, 2):
            if not corner[1] <= y < corner[1] + width:
                self.obstacle(siege.WALL, (corner[0], y), 2)
        self.shown(gate, is_open)
        middle = struct.unpack('<ii', self.uc.mem_read(pieces[len(pieces) // 2] + 0xc, 8))
        end = middle[0] + 16, middle[1] + 16
        return end, self.call(0x1701f0, (self.point(*start), self.point(*end)), this=self.field)


def rectangle(cells):
    """Cells that fill a rectangle, as x0,y0,x1,y1 (past the last); - for none."""
    if not cells:
        return '-'
    x0, x1 = min(x for x, _ in cells), max(x for x, _ in cells) + 1
    y0, y1 = min(y for _, y in cells), max(y for _, y in cells) + 1
    if len(cells) != (x1 - x0) * (y1 - y0):
        raise RuntimeError('the cells are no rectangle')
    return '{},{},{},{}'.format(x0, y0, x1, y1)


def scene(rng):
    level, width = rng.randint(1, 3), rng.choice([4, 6, 8, 10, 10, 12])
    corner = rng.randint(44, 52), rng.randint(40, 52)
    hits = 50 * level
    lost = rng.choice([0, 0, rng.randrange(hits), hits - 1, hits])
    is_open = lost < hits and rng.random() < 0.4
    passable = is_open or lost == hits
    creatures, taken = [], set()
    if not passable:
        taken = {(x, y) for x in range(corner[0], corner[0] + 2) for y in range(corner[1], corner[1] + width)}
    for _ in range(rng.choice([0, 1, 1, 2, 4])):
        size = rng.randint(2, 6)
        at = corner[0] + rng.randint(-5, 10), corner[1] + rng.randint(-5, width + 3)
        cells = {(at[0] + i, at[1] + j) for i in range(size) for j in range(size)}
        if not cells & taken:
            taken |= cells
            creatures.append((at, size, int(rng.random() < 0.8)))
    size = rng.randint(2, 6)
    at = [corner[0] + rng.randint(-10, 2), corner[1] + rng.randint(-8, width + 4)]
    step = rng.choice([(1, 0), (1, 1), (1, -1), (0, 1), (0, -1)])
    path = [(at[0] + step[0] * i, at[1] + step[1] * i) for i in range(rng.randint(2, 10))]
    return level, corner, width, lost, is_open, creatures, size, rng.random() < 0.65, path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=500)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(74)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# tools/testbench/castle_gate.py; see its text for the functions',
             '# hits: level, hits -> damage:added:lost in all:new look:animation after each blow',
             '# damage: level base offense school abilities(hex) wall -> damage',
             '# middle: corner width -> number of the piece',
             '# scene: level corner width lost open | creatures x,y,size,alive | size walks path | open somebody-in',
             '#   -> choice cells of the open gate | open somebody-in -> closing, flagged cells after it',
             '# line: level corner width open from -> to, answer']
    total = {}

    def write(kind, text):
        total[kind] = total.get(kind, 0) + 1
        lines.append(kind + ' ' + text)

    for i in range(200):
        level = 1 + i % 3
        blows = [rng.choice([0, 1, rng.randrange(60), 49, 50, 51, rng.randrange(1, 200)]) for _ in range(rng.randint(2, 9))]
        hits, steps = bench.hits(level, blows)
        write('hits', '{} {} {}'.format(level, hits, steps))
    for i in range(300):
        level, wall, school = 1 + i % 3, rng.randrange(3), rng.randrange(6)
        offense = rng.choice([1, 2, 0.5, rng.randrange(1, 60) / 10])
        abilities = sorted(rng.sample([0x1c, 0x2b, 0x35, 0x1f, 0x0b, 0x2c, 0x42], rng.randint(0, 2)))
        base = rng.choice([1, 2, 3, rng.randrange(1, 2000)])
        result = bench.damage(level, base, offense, school, abilities, wall)
        write('damage', '{} {} {} {} {} {} -> {}'.format(
            level, base, offense, school, ','.join('%x' % a for a in abilities) or '-', wall, result))
    for width in range(2, 16, 2):
        for corner in ((48, 46), (30, 20)):
            write('middle', '{},{} {} -> {}'.format(*corner, width, bench.middle(corner, width)))
    for _ in range(args.count):
        world = scene(rng)
        level, corner, width, lost, is_open, creatures, size, walks, path = world
        before, choice, flagged, after, closing, left, _ = bench.scene(*world)
        write('scene', '{} {},{} {} {} {} | {} | {} {} {} | {} {} -> {} {} | {} {} -> {} {}'.format(
            level, *corner, width, lost, int(is_open),
            ' '.join('{},{},{},{}'.format(*at, s, alive) for at, s, alive in creatures),
            size, int(walks), ' '.join('{},{}'.format(*p) for p in path),
            *before, choice, rectangle(flagged), *after, closing, left))
    for _ in range(300):
        corner, width = (rng.randint(44, 52), rng.randint(40, 50)), rng.choice([4, 6, 10])
        start = corner[0] * 16 + rng.randint(-200, 240), (corner[1] * 16) + rng.randint(-160, width * 16 + 160)
        level, is_open = rng.randint(1, 3), rng.random() < 0.3
        end, answer = bench.line(level, corner, width, is_open, start)
        write('line', '{} {},{} {} {} {},{} -> {},{} {}'.format(level, *corner, width, int(is_open), *start, *end, answer & 0xff))
    args.out.write_text('\n'.join(lines) + '\n')
    print(total)


if __name__ == '__main__':
    main()
