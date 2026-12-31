#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for what members of an army have for a while.

Runs sequences of the exe's own operations on two army members (stacks of creatures on the
real vftable of t_creature): a bonus until the next battle (251e30 and, if there is none
from that source yet, 251520), movement for some days (241af0 over an array of seven, the
others empty, with 251a40 and 251ac0), a new day (250ca0), the end of a battle (251da0) and
the merging of two stacks (23ce30). Fixture boundaries: the creature traits table holds only
the fixture's Move values; putting a spell on a member and spending movement are plain writes
to the field. The kinds of the sources are arbitrary different triples: the exe only compares
them. See decomp/bonuses.md.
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
MEMBERS = {'a': HEAP, 'b': HEAP + 0x200}
EMPTY, ARRAY, SOURCE = HEAP + 0x400, HEAP + 0x600, HEAP + 0x700
CREATURE_VFT = 0x984624
TRAITS, TRAITS_LOADED, TRAITS_SIZE = 0xab2858, 0xab6919, 0xe0
STATS = {'luck': 0, 'morale': 1, 'movement': 5}
UNTIL_BATTLE = {'rainbow': 'luck:2', 'oyster': 'luck:1', 'buoy': 'morale:1', 'abbey': 'morale:2',
                'blattner': 'morale:1,luck:1'}
TIMED = {'stables': (500, 7), 'oasis': (1000, 1), 'watering_hole': (750, 1), 'rally_flag': (100, 28)}
SOURCES = list(UNTIL_BATTLE) + list(TIMED)
SPELLS = [0x39, 0x92, 0x99]


def signed(value):
    return value - (1 << 32) if value >= 1 << 31 else value


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(HEAP, 0x1000)
        self.o.uc.mem_write(TRAITS_LOADED, b'\x01')

    def source(self, name):
        i = SOURCES.index(name)
        for k, value in enumerate((10 + i // 2, i % 2, i % 3)):
            self.o.word(SOURCE + 4 * k, value)
        return SOURCE

    def start(self, moves):
        o = self.o
        o.arena_next = reference.ARENA
        o.uc.mem_write(HEAP, bytes(0x1000))
        for i, (member, move) in enumerate(zip((MEMBERS['a'], MEMBERS['b'], EMPTY), moves + (0,))):
            o.word(member + 8, CREATURE_VFT)
            o.word(member + 0x9c, i + 3)
            o.word(member + 0xa0, 10 if member != EMPTY else 0)
            o.word(TRAITS + (i + 3) * TRAITS_SIZE + 0x5c, move)

    def step(self, op):
        """One operation; what the exe said about it, if it says something."""
        o, words = self.o, op.split()
        kind = words[0]
        if kind == 'merge':
            o.call(0x23ce30, (MEMBERS['b'],), this=MEMBERS['a'])
            return ''
        if kind == 'day':
            for member in MEMBERS.values():
                o.call(0x250ca0, (0, 0, 0, 0), this=member)
            return ''
        member = MEMBERS[words[1]]
        if kind == 'battle':
            o.call(0x251da0, (), this=member)
        elif kind == 'spell':
            spell = int(words[2], 16)
            at = member + 0x84 + spell // 32 * 4
            o.word(at, o.read_word(at) | 1 << spell % 32)
        elif kind == 'spend':
            left = struct.unpack('<f', o.uc.mem_read(member + 0x70, 4))[0]
            o.uc.mem_write(member + 0x70, struct.pack('<f', max(left - int(words[2]), 0)))
        elif kind == 'until':
            if int(o.call(0x251e30, (self.source(words[2]),), this=member)) & 0xff:
                return '0'
            for gift in words[3].split(','):
                stat, amount = gift.split(':')
                o.call(0x251520, (STATS[stat], int(amount), self.source(words[2])), this=member)
            return '1'
        elif kind == 'days':
            for i in range(7):
                o.word(ARRAY + 0x10 + 4 * i, member if i == 2 else EMPTY)
            args = (int(words[3]), self.source(words[2]), int(words[4]))
            return str(int(o.call(0x241af0, args, this=ARRAY)) & 0xff)
        return ''

    def bonuses(self, member, vector, size):
        o = self.o
        first, end = o.read_word(member + vector + 4), o.read_word(member + vector + 8)
        for at in range(first, end, size):
            stat, amount, *source = [signed(o.read_word(at + 4 * k)) for k in range(5)]
            i = next(i for i in range(len(SOURCES)) if [10 + i // 2, i % 2, i % 3] == source)
            days = str(o.read_word(at + 0x14)) if size == 0x18 else '-'
            name = next(n for n, s in STATS.items() if s == stat)
            yield '{}/{}/{}/{}'.format(SOURCES[i], name, amount, days)

    def state(self, member):
        o = self.o
        sums = [signed(o.read_word(member + 0x10 + 4 * s)) for s in STATS.values()]
        left = struct.unpack('<f', o.uc.mem_read(member + 0x70, 4))[0]
        have = list(self.bonuses(member, 0x50, 0x14)) + list(self.bonuses(member, 0x60, 0x18))
        spells = ['{:x}'.format(s) for s in range(192) if o.read_word(member + 0x84 + s // 32 * 4) >> s % 32 & 1]
        return '{} {:g} {} {}'.format(','.join(map(str, sums)), left, ','.join(have) or '-', ','.join(spells) or '-')


def some_step(rng):
    who = rng.choice('ab')
    kind = rng.choice(['until'] * 5 + ['days'] * 4 + ['day'] * 4 + ['merge', 'battle', 'spend', 'spell', 'spell'])
    if kind in ('merge', 'day'):
        return kind
    if kind == 'until':
        source = rng.choice(list(UNTIL_BATTLE))
        return 'until {} {} {}'.format(who, source, UNTIL_BATTLE[source])
    if kind == 'days':
        source = rng.choice(list(TIMED))
        return 'days {} {} {} {}'.format(who, source, *TIMED[source])
    if kind == 'spell':
        return 'spell {} {:x}'.format(who, rng.choice(SPELLS))
    return kind + ' ' + who + (' {}'.format(rng.randint(1, 2500)) if kind == 'spend' else '')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=600)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(317)
    stables = 'days a stables 500 7'
    cases = [((5, 5), steps) for steps in (
        [stables, stables], [stables, 'day', stables], [stables] + ['day'] * 6, [stables] + ['day'] * 7,
        [stables, 'day', 'days b stables 500 7', 'merge'], [stables, 'merge'],
        ['days b stables 500 7', 'merge'])]
    while len(cases) < args.count:
        steps = [some_step(rng) for _ in range(rng.randint(1, 14))]
        cases.append(((rng.randint(0, 45), rng.randint(0, 45)), steps))
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# move a,b (table Move of the two stacks); steps -> answers | state of a | state of b',
             '# answers: whether each until/days step gave something; state: luck,morale,movement',
             '# movement-left source/stat/amount/days,.. (days - until the battle) spells(hex)']
    for moves, steps in cases:
        bench.start(moves)
        bench.step('day')  # everybody rested
        answers = ''.join(bench.step(op) for op in steps)
        lines.append('{},{}; {} -> {} | {} | {}'.format(
            *moves, '; '.join(steps), answers or '-', *(bench.state(m) for m in MEMBERS.values())))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe bonus fixtures'.format(len(cases)))


if __name__ == '__main__':
    main()
