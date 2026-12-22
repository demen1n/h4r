#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for what a won battle brings.

Runs the original code of: the experience of each level (32b470), the split of experience
among an army's heroes (240e40), necromancy (3fbae0) and the resurrection skill (3fb9e0).
Members, armies and heroes are plain memory whose virtual methods answer with the
fixture's numbers. Boundaries: the skill bonus of artifacts (325270) is 0, the number of
necromancy towers of the player (3e3070, already times 10) and the grail's kind come from
the fixture, a creature's experience (255370 +0x74) too, "the best hero with the skill"
(241700) returns the fixture's hero and "add creatures to an army" (240c00) only notes its
arguments. No player is given, so the player's level limit isn't covered.
See decomp/battle_outcome.md.
"""
import argparse
import importlib.util
import random
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_ECX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

BASE = reference.BASE
DATA = 0x7000000
CODE = DATA + 0x8000
ARMY, KILLED, RAISED, ANSWER, TRAITS, GRAIL = (DATA + 0x100 * i for i in range(1, 7))
MEMBERS = DATA + 0x1000
STEP = 0x800
SKELETON, GHOST, VAMPIRE = 53, 25, 61
UNDEAD, MECHANICAL, ELEMENTAL = 0x4d, 0x2a, 0x11
RESURRECTION, NECROMANCY = 0x17, 0x1d


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.uc = self.o.uc
        self.uc.mem_map(DATA, 0x10000)
        try:
            self.uc.mem_map(0, 0x1000)  # fs:[0], the exception list
        except Exception:
            pass  # already mapped by the shared bench
        self.next_code = CODE
        self.added = []
        self.experience = {}
        object_table, part_table, army_table, grail_table = (DATA + 0x400 + 0x100 * i for i in range(4))
        self.tables = object_table, part_table, army_table
        w, put = self.o.read_word, self.o.word
        # The member object: is it dead, is it a creature.
        put(object_table + 0xb0, self.method(0, lambda this, a: w(this + 0x700)))
        put(object_table + 0x58, self.method(0, lambda this, a: w(this + 0x704)))
        # Its +8 part: the hero behind it, number, type, experience, mastery, abilities.
        put(part_table + 0x14, self.method(0, lambda this, a: w(this - 8 + 0x708)))
        put(part_table + 0x40, self.method(0, lambda this, a: w(this - 8 + 0x70c)))
        put(part_table + 0x1c, self.method(0, lambda this, a: w(this - 8 + 0x710)))
        put(part_table + 0x2c, self.method(1, lambda this, a: w(this - 8 + 0x70c) * self.experience[w(this - 8 + 0x710)]))
        put(part_table + 0x50, self.method(1, lambda this, a: w(this - 8 + 0x6f0 + 4 * a[0])))
        put(part_table + 0x68, self.method(1, lambda this, a: int(w(this - 8 + 0x714) == a[0])))
        # The army: whose grail counts, and whether it is of the asked kind (2, death).
        put(army_table + 0x1c, self.method(0, lambda this, a: GRAIL))
        put(grail_table + 4, self.method(1, lambda this, a: int(self.grail and a[0] == 2)))
        put(GRAIL, grail_table)
        # The army as a map object (its other base, at +4): on no map.
        put(ANSWER + 0x1c, self.method(0, lambda this, a: 0))
        for army in (ARMY, KILLED, RAISED):
            put(army, army_table)
            put(army + 4, ANSWER)
        self.at(0x44c2f0, 0, lambda this, a: 0)  # the player: none
        self.at(0x725270, 0, lambda this, a: 0)  # cdecl
        self.at(0x7e3070, 0, lambda this, a: self.towers)
        self.at(0x641700, 1, lambda this, a: self.hero)
        self.at(0x655370, 0, self.traits)  # cdecl
        self.at(0x640c00, 3, self.add)

    def traits(self, _this, _args):
        creature = self.o.read_word(self.uc.reg_read(UC_X86_REG_ESP) + 4)
        self.o.word(TRAITS + 0x74, self.experience[creature])
        return TRAITS

    def add(self, this, args):
        self.added.append((this, args[0], args[1]))
        return 1

    def method(self, pops, answer):
        address = self.next_code
        self.next_code += 0x10
        self.uc.mem_write(address, b'\xc3')
        self.at(address, pops, answer)
        return address

    def at(self, address, pops, answer):
        """Answer calls to `address`; the callee takes `pops` arguments off the stack."""
        def hook(uc, _address, _size, _data):
            sp = uc.reg_read(UC_X86_REG_ESP)
            args = [self.o.read_word(sp + 4 + 4 * i) for i in range(pops)]
            result = answer(uc.reg_read(UC_X86_REG_ECX), args)
            uc.reg_write(UC_X86_REG_EAX, result & 0xffffffff)
            uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
            uc.reg_write(UC_X86_REG_ESP, sp + 4 + 4 * pops)
        self.uc.hook_add(UC_HOOK_CODE, hook, begin=address, end=address)

    def member(self, index, army, slot, hero=False, dead=False, level=1, creature=0, count=0, ability=0):
        at = MEMBERS + STEP * index
        self.uc.mem_write(at, bytes(STEP))
        self.o.word(at, self.tables[0])
        self.o.word(at + 8, self.tables[1])
        self.o.word(at + 0x6a0, level)
        self.o.word(at + 0x700, int(dead))
        self.o.word(at + 0x704, 0 if hero or count == 0 else at)
        self.o.word(at + 0x708, at if hero else 0)
        self.o.word(at + 0x70c, count)
        self.o.word(at + 0x710, creature)
        self.o.word(at + 0x714, ability)
        self.o.word(army + 0x10 + 4 * slot, at)
        return at

    def share(self, amount, heroes):
        at = [self.member(i, ARMY, i, hero=h is not None, dead=bool(h and h < 0), level=abs(h or 0))
              for i, h in enumerate(heroes)]
        self.o.call(0x240e40, (amount, 0, 0), this=ARMY)
        return [self.o.read_word(a + 0x630) for a in at]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(72)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# level <n> -> experience',
             '# share <amount> <levels, - no hero, negative dead> -> experience of each slot',
             '# necromancy <mastery> <level> <towers percent> <death grail> <exp of skeleton,ghost,vampire> '
             '<killed count:exp:ability, ..> -> creature count, or -',
             '# resurrection <mastery> <lost count:ability, ..> -> returned of each']
    for level in range(1, 76):
        lines.append('level {} -> {}'.format(level, bench.o.call(0x32b470, (level,), callee_pop=False)))
    for _ in range(400):
        heroes = [None if rng.random() < 0.45 else rng.randint(1, 40) * (-1 if rng.random() < 0.15 else 1) for _ in range(7)]
        amount = rng.choice([1, 2, rng.randint(1, 60), rng.randint(1, 5000), rng.randint(1, 2000000)])
        got = bench.share(amount, heroes)
        lines.append('share {} {} -> {}'.format(
            amount, ','.join('-' if h is None else str(h) for h in heroes), ','.join(map(str, got))))
    excluded = (0, 0, 0, 0, UNDEAD, MECHANICAL, ELEMENTAL, 0x33)
    for _ in range(600):
        mastery, level = rng.randint(0, 4), rng.randint(1, 40)
        bench.towers, bench.grail = 10 * rng.choice([0, 0, 1, 3, 9]), rng.random() < 0.2
        own = rng.choice([(16, 80, 200), (rng.randint(1, 40), rng.randint(20, 150), rng.randint(100, 400))])
        bench.experience = dict(zip((SKELETON, GHOST, VAMPIRE), own))
        bench.hero = bench.member(0, ARMY, 0, hero=True, level=level)
        bench.o.word(bench.hero + 0x6f0 + 4 * NECROMANCY, mastery)
        killed = []
        for slot in range(7):
            count = 0 if rng.random() < 0.4 else rng.choice([1, 3, rng.randint(1, 200)])
            exp, ability = rng.choice([4, 9, 30, rng.randint(1, 1500)]), rng.choice(excluded)
            bench.experience[100 + slot] = exp
            bench.member(1 + slot, KILLED, slot, creature=100 + slot, count=count, ability=ability)
            killed.append('{}:{}:{:x}'.format(count, exp, ability))
        bench.added = []
        bench.o.call(0x3fbae0, (ARMY, DATA + 0x50, KILLED, ANSWER + 0x40, RAISED), callee_pop=False)
        result = '-' if not bench.added else '{} {}'.format(*bench.added[0][1:])
        lines.append('necromancy {} {} {} {} {} {} -> {}'.format(
            mastery, level, bench.towers, int(bench.grail), ','.join(map(str, own)), ','.join(killed), result))
    for _ in range(200):
        mastery = rng.randint(0, 4)
        bench.hero = bench.member(0, ARMY, 0, hero=True)
        bench.o.word(bench.hero + 0x6f0 + 4 * RESURRECTION, mastery)
        lost = []
        for slot in range(7):
            count = 0 if rng.random() < 0.4 else rng.choice([1, 2, 3, 5, rng.randint(1, 300)])
            ability = rng.choice(excluded)
            bench.member(1 + slot, KILLED, slot, creature=100 + slot, count=count, ability=ability)
            lost.append('{}:{:x}'.format(count, ability))
        bench.added = []
        bench.o.call(0x3fb9e0, (ARMY, KILLED, RAISED, 1), callee_pop=False)
        back = {c - 100: n for army, c, n in bench.added if army == ARMY}
        shown = {c - 100: n for army, c, n in bench.added if army == RAISED}
        assert back == shown
        lines.append('resurrection {} {} -> {}'.format(
            mastery, ','.join(lost), ','.join(str(back.get(i, 0)) for i in range(7))))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe battle reward fixtures'.format(len(lines) - 5))


if __name__ == '__main__':
    main()
