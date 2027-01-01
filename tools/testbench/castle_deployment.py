#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for where armies start in a siege (decomp/siege.md).

The castle is put on the field as in castle_field.py (1615a0 executed). Then, executed whole:
22d4b0, which chooses how the armies stand, and 22da90 for both of them: the start places
(the table made by 224270), towers (177820, 1f67b0, 1f6670), the way to the front wall and
back (1651e0, 183a10, 22e2d0, 22e110, 163ec0) and the rows pulled together (22e3b0).
Who keeps to the wall is asked with the exe's own table of spells creatures have (256d40).

Supplied: the members of the armies (how many, abilities, number of the creature) and the
flags of spells (4643a0, which reads table.Spells). Replaced: making a battle creature
(1eb050), which loads pictures - the prepared one is given; its animation (1f5d90, 1d5160);
set_influences (175a50); 4c2f0 (the player of an army: none, which also answers that the
computer doesn't split its troops, 22d610); and what castle_field.py and castle_towers.py
replace. Not covered: bridges and the splitting of troops.

22da90 doesn't look whether a start place is taken. Who gets into a tower then shares some of
its cells, and that is recorded. The other scenarios like that are left out and counted: the
port refuses them, and the game's own castles (run with `--inputs`) have none. `--inputs FILE` takes castles as castle_field.py does; the
armies are made up.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

spec = importlib.util.spec_from_file_location('castle_field', Path(__file__).with_name('castle_field.py'))
castle_field = importlib.util.module_from_spec(spec)
spec.loader.exec_module(castle_field)
siege = castle_field.siege

DAMAGE, DEFAULT, SPELLS, HERO = 0x2000, 0x2000000, 218, -1
# Spells a creature may have as its usual one, made up; the exe looks at them only once.
USUAL = [s for s in range(SPELLS) if s % 3 != 2]


class Bench(castle_field.Bench):
    def __init__(self, exe):
        super().__init__(exe)
        self.call(0x224270)
        self.hook(0x1eb050, self.made, pop=32)
        self.hook(0x1f5d90, lambda this, arg: 0, pop=0)
        self.hook(0x1d5160, lambda this, arg: 1, pop=0)
        self.hook(0x175a50, lambda this, arg: 0, pop=0)
        self.hook(0x4c2f0, lambda this, arg: 0, pop=0)
        self.hook(0x163b00, lambda this, arg: 0, pop=4)
        self.hook(0x4643a0, lambda this, arg: self.spell(arg(1)), pop=0)
        # Static: before any field is made and forgotten.
        self.spell_records = self.alloc(0x40 * (SPELLS + 1))
        self.flags_of_spells(())
        self.call(0x256d40, (0,))
        self.mark = self.o.arena_next

    def spell(self, number):
        if not 0 <= number < SPELLS:
            raise RuntimeError('unexpected spell {}'.format(number))
        return self.spell_records + 0x40 * number

    def flags_of_spells(self, hurting):
        for number in range(SPELLS):
            flags = (DAMAGE if number in hurting else 0) | (DEFAULT if number in USUAL else 0)
            self.o.word(self.spell_records + 0x40 * number + 0x3c, flags)

    def made(self, this, arg):
        """The next one of the prepared creatures. 162970 will put it at the start place
        without a look at who is there, so the look is here."""
        side, slot = self.current = next(self.order)
        size = self.members[self.current][1]
        formation = self.formations[side]
        x, y = struct.unpack('<ii', self.uc.mem_read(0xaaf1e0 + 8 * (7 * (2 * formation + side) + slot), 8))
        x, y = x - (size - 1) // 2, y - (size - 1) // 2
        shape = self.uc.mem_read(self.o.read_word(self.footprint(size) + 8), size * size)
        if any(shape[i * size + j] and self.taken_at(x + i, y + j) for i in range(size) for j in range(size)):
            self.squeezed.append(self.current)
        return self.fixtures[self.current]

    def taken_at(self, x, y):
        if not self.on_field(x, y):
            return True
        cell = self.cell(x, y)
        if self.uc.mem_read(cell + 1, 1)[0] & 4:
            return True
        head = self.o.read_word(cell + 8)
        node = self.o.read_word(head)
        while node != head:
            if self.o.read_word(node + 8) in self.blocking:
                return True
            node = self.o.read_word(node)
        return False

    def next_piece(self, part):
        piece = super().next_piece(part)
        if self.parts[part][4]:
            self.blocking.add(piece)
        return piece

    def army(self, side, members, formation):
        o, army = self.o, self.alloc(0x40)
        o.word(army + 0x2c, formation)
        for slot, member in enumerate(members):
            who = self.alloc(0x300)
            first, second = who + 0x100, who + 0x200
            o.word(army + 0x10 + 4 * slot, who)
            o.word(who, first)
            o.word(who + 8, second)
            o.word(first + 0xa8, self.answer(0))
            o.word(first + 0xb0, self.answer(0))
            o.word(second + 0x40, self.answer(int(member is not None)))
            o.word(second + 0x30, self.answer(10))
            o.word(second + 0x14, self.answer(0))
            if member is None:
                continue
            number, size, abilities = member
            o.word(second + 0x1c, self.answer(number))
            o.word(second + 0x68, self.asked(abilities))
            keep, self.place = self.place, lambda *_: None
            self.fixtures[side, slot] = self.creature((0, 0), size)
            self.place = keep
            self.members[side, slot] = member
        return army

    def run(self, level, parts, armies, formation, hurting):
        self.blocking = set()
        self.prepare(level, parts)
        self.formations = [formation, {1: 3, 2: 3, 3: 4}[level]]
        o = self.o
        self.flags_of_spells(hurting)
        window, context, answers = self.alloc(0x200), self.alloc(0x40), self.alloc(0x10)
        o.word(window + 0x104, self.field)
        o.word(window + 0x140, context)
        o.word(context, answers)
        o.word(answers + 4, self.answer(0, pop=4))
        self.fixtures, self.members, self.squeezed = {}, {}, []
        # The defender's own choice is never looked at behind walls.
        for side, members in enumerate(armies):
            o.word(context + 8 + 4 * side, self.army(side, members, [formation, 2][side]))
        self.order = iter(sorted(self.fixtures))
        self.blocking |= set(self.fixtures.values())
        self.call(0x22d4b0, (level,), this=window)
        places = {}
        for key, who in sorted(self.fixtures.items()):
            x, y, _ = struct.unpack('<iii', self.uc.mem_read(who + 0xc, 12))
            places[key] = x, y, self.uc.mem_read(who + 0x9bc, 1)[0]
        return places


def army(rng, creatures):
    """Seven places: nobody, a hero, or a creature with its own abilities."""
    def member():
        if rng.random() < 0.15:
            return None
        number = rng.choice([HERO] + creatures[0] * 2 + creatures[1]) if rng.random() < 0.9 else HERO
        return number, rng.randint(3, 7), creatures[2].get(number, ())
    return [member() for _ in range(7)]


def made_up(rng):
    """A front wall with a gate in front of the start places, towers where somebody starts or
    passes, and something behind the wall."""
    level = rng.choice([1, 2, 3, 3])
    front, gate = rng.randint(47, 52), rng.randint(36, 56)
    parts = [(siege.GATE, (16 * front, 16 * gate), (2, 8), 0, 1)]
    for first, last in ((18, gate), (gate + 8, 84)):
        parts.append((siege.WALL, (16 * front, 16 * first), (2, last - first), 0, 1))
    for at in rng.sample([(36, 38), (25, 50), (36, 61)], rng.randint(0, 3)):
        size = rng.randint(7, 9)
        parts.append((siege.TOWER, (16 * (at[0] - 4), 16 * (at[1] - 4)), (size, size), rng.randint(40, 120), 0))
    for _ in range(rng.randint(0, 5)):
        size = rng.choice([(2, 2), (3, 3), (2, 4), (4, 2)])
        at = rng.randint(30, front - 3), rng.randint(20, 78)
        parts.append((siege.WALL, (16 * at[0], 16 * at[1]), size, 0, 1))
    return level, parts


def written_army(members):
    return ' '.join('-' if m is None else '{},{}'.format(*m[:2]) for m in members)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--inputs', type=Path)
    parser.add_argument('--count', type=int, default=200)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(2274)
    abilities = {}
    for line in (siege.reference.ROOT / 'crates/h4-rules/tests/creature_abilities.tsv').read_text().splitlines():
        if not line.startswith('#'):
            words = line.split()
            abilities[int(words[0])] = tuple(int(w, 16) for w in words[1:])
    own = {}
    for number in sorted(abilities):
        spell = bench.call(0x256d40, (number,))
        if spell != 0xffffffff:
            own[number] = spell
    creatures = sorted(own), sorted(abilities), abilities
    spells = sorted(set(own.values()))
    castles = args.inputs and [castle_field.read(line) for line in args.inputs.read_text().splitlines()]
    lines = ['# Buka 3.0 SHA-256 ' + siege.reference.SHA256,
             '# tools/testbench/castle_deployment.py; the ground is made by ground_of of castle_field.py',
             '# spell: creature -> its usual spell, if all but 2, 5, 8... can be one',
             '# place: formation of attackers | level | parts as in castle_field_vectors.tsv',
             '#   | spells that do damage | attackers | defenders: creature (-1 a hero),size by slots',
             '#   -> places of both by slots: x,y (1/16 of a cell),is in a tower']
    lines += ['spell {} -> {}'.format(*pair) for pair in own.items()]
    made = left_out = inside = 0
    while made < args.count:
        level, parts = castles[made % len(castles)] if castles else made_up(rng)
        armies, formation = [army(rng, creatures) for _ in range(2)], rng.randint(0, 2)
        hurting = [s for s in spells if rng.random() < 0.5]
        places = bench.run(level, parts, armies, formation, hurting)
        if any(not places[key][2] for key in bench.squeezed):
            left_out += 1
            if castles:
                made += 1
            continue
        made += 1
        inside += sum(p[2] for p in places.values())
        lines.append('place {} | {} | {} | {} | {} -> {}'.format(
            formation, castle_field.written(level, parts), ' '.join(map(str, hurting)) or '-',
            *map(written_army, armies), ' '.join('{},{},{}'.format(*p) for p in places.values())))
    args.out.write_text('\n'.join(lines) + '\n')
    print(made, 'scenarios,', left_out, 'left out,', inside, 'in a tower')


if __name__ == '__main__':
    main()
