#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the skills a hero is offered and gains.

Runs the original code of: the skills offered at a new level (32a9a0), a hero raising its
levels by itself up to its experience (32bc30 without a player), the class that fits a set
of skills (337b80 with 337ac0) and the lowest level that explains them (338250). The
skill requirements and the class records are built by the exe itself.

Fixture boundaries: the skill weights of a class (337a60, table.skill_weights) are the
made-up numbers of `weight`, as the game's table must not be published; the reader of the
skill names (453750) and the search for a class's name and
description (313920) do nothing; artifacts add nothing (325340, 325270); no skill brings
a spell (the list 156b30 is empty). See decomp/hero_skills.md.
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
HERO, MAP, VECTOR, LIST, EMPTY, VTABLE, STUB = (0x7000000 + 0x1000 * i for i in range(7))
RNG = 0xac2018
SKILLS, CLASSES = 36, 48


def weight(hero_class, skill):
    """Stands for table.skill_weights: 0..5, with zeros, different for every class."""
    return (hero_class * 7 + skill * 5 + hero_class * skill) % 6


def signed(value):
    return value - (1 << 32) if value >= 1 << 31 else value


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(HERO, 0x10000)
        # The object's own vftable, with "is this spell on the hero" answering no.
        self.o.uc.mem_write(VTABLE, bytes(self.o.uc.mem_read(0x989310, 67 * 4)))
        self.o.uc.mem_write(STUB, b'\x31\xc0\xc2\x04\x00')  # xor eax, eax; ret 4
        self.o.word(VTABLE + 0xb8, STUB)
        self.at(0x737a60, 0, lambda a: weight(a[0], a[1]))  # cdecl
        self.at(0x853750, 0, lambda a: 0)
        self.at(0x713920, 0, lambda a: 0)
        self.at(0x725340, 0, lambda a: 0)
        self.at(0x725270, 0, lambda a: 0)
        self.at(0x556b30, 0, lambda a: EMPTY)
        # Let the exe build its static tables once; later cases reuse the memory after them.
        self.arena = None
        self.offer(0, 0, 5, 0, {0: 0, 10: 0}, (1 << SKILLS) - 1)
        self.best_class({0: 0})
        self.raise_levels(1000000, 0, 0, 0, 1, 0, {0: 0, 10: 0}, (1 << SKILLS) - 1)
        self.arena = self.o.arena_next

    def at(self, address, pops, answer):
        def hook(uc, _address, _size, _data):
            sp = uc.reg_read(UC_X86_REG_ESP)
            args = [self.o.read_word(sp + 4 + 4 * i) for i in range(2)]
            uc.reg_write(UC_X86_REG_EAX, answer(args) & 0xffffffff)
            uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
            uc.reg_write(UC_X86_REG_ESP, sp + 4 + 4 * pops)
        self.o.uc.hook_add(UC_HOOK_CODE, hook, begin=address, end=address)

    def hero(self, seed, hero_class, level, offered, skills, allowed):
        o = self.o
        if self.arena is not None:
            o.arena_next = self.arena
        o.uc.mem_write(HERO, bytes(0x1000))
        o.word(HERO, VTABLE)
        o.word(HERO + 8, 0x989298)
        o.word(HERO + 0x7f4, 0x989288)
        o.word(HERO + 0x638, hero_class)
        o.word(HERO + 0x69c, offered)
        o.word(HERO + 0x6a0, level)
        for i in range(SKILLS):
            o.word(HERO + 0x6f0 + 4 * i, skills.get(i, -1))
        o.uc.mem_write(MAP + 0x44, struct.pack('<Q', allowed))
        o.word(RNG, seed)

    def state(self):
        """The offer's own memory of the hero and the generator, to compare the rolls made."""
        return self.o.read_word(HERO + 0x69c), self.o.read_word(RNG)

    def offer(self, *hero):
        self.hero(*hero)
        self.o.uc.mem_write(VECTOR, bytes(16))
        self.o.call(0x32a9a0, (VECTOR, MAP), this=HERO)
        at, end = self.o.read_word(VECTOR + 4), self.o.read_word(VECTOR + 8)
        return [(self.o.read_word(a), self.o.read_word(a + 4)) for a in range(at, end, 8)]

    def raise_levels(self, experience, wounds, *hero):
        self.hero(*hero)
        self.o.word(HERO + 0x630, experience)
        self.o.word(HERO + 0x7ec, wounds)
        self.o.call(0x32bc30, (MAP, 0, 0, 0), this=HERO)
        skills = {i: signed(self.o.read_word(HERO + 0x6f0 + 4 * i)) for i in range(SKILLS)}
        skills = {i: m for i, m in skills.items() if m >= 0}
        return self.o.read_word(HERO + 0x6a0), self.o.read_word(HERO + 0x7ec), skills

    def with_skills(self, skills):
        """A std::vector of (skill, mastery)."""
        self.o.uc.mem_write(LIST, b''.join(struct.pack('<ii', *s) for s in sorted(skills.items())))
        self.o.uc.mem_write(VECTOR, struct.pack('<IIII', 0, LIST, LIST + 8 * len(skills), LIST + 8 * len(skills)))

    def best_class(self, skills):
        self.with_skills(skills)
        best = signed(int(self.o.call(0x337b80, (VECTOR,), callee_pop=False)))
        scores = [signed(int(self.o.call(0x337ac0, (c, VECTOR), callee_pop=False))) for c in range(CLASSES)]
        return best, scores

    def lowest_level(self, hero_class, skills):
        self.with_skills(skills)
        return int(self.o.call(0x338250, (hero_class, VECTOR), callee_pop=False))


def show(skills):
    return ','.join('{}:{}'.format(*s) for s in sorted(skills.items())) or '-'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(105)
    everything = (1 << SKILLS) - 1

    def allowed():
        return everything if rng.random() < 0.6 else everything & rng.getrandbits(SKILLS) | rng.getrandbits(SKILLS) & everything

    def some_skills(share):
        primaries = rng.sample(range(9), rng.randint(0, 5))
        found = {p: rng.randint(0, 4) for p in primaries}
        for s in range(9, SKILLS):
            if rng.random() < share:
                found[s] = rng.randint(0, 4)
        return found

    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# the weight of a skill for a class: (class*7 + skill*5 + class*skill) % 6; skills as skill:mastery',
             '# offer <seed> <class> <level> <level combat was last offered at> <skills> <allowed, hex> '
             '-> <offered in order> <last offered> <seed after>',
             '# raise <seed> <class> <level> <last offered> <skills> <allowed> <experience> <wounds> '
             '-> <level> <wounds> <skills> <last offered> <seed after>',
             '# class <skills> -> <best class> <score of every class>',
             '# lowest <class> <skills> -> <level>']
    for _ in range(700):
        level = rng.randint(1, 30)
        hero = (rng.getrandbits(32), rng.randrange(CLASSES), level, rng.randint(0, level),
                some_skills(rng.choice((0, 0.1, 0.3, 0.8, 1))), allowed())
        found = bench.offer(*hero)
        lines.append('offer {} {} {} {} {} {:x} -> {} {} {}'.format(
            *hero[:4], show(hero[4]), hero[5], ','.join('{}:{}'.format(*s) for s in found) or '-', *bench.state()))
    for _ in range(200):
        level = rng.randint(1, 12)
        hero = (rng.getrandbits(32), rng.randrange(11), level, 0, some_skills(0.1), allowed())
        experience, wounds = rng.randint(0, 200000), rng.randint(0, 90)
        after = bench.raise_levels(experience, wounds, *hero)
        lines.append('raise {} {} {} {} {} {:x} {} {} -> {} {} {} {} {}'.format(
            *hero[:4], show(hero[4]), hero[5], experience, wounds, after[0], after[1], show(after[2]), *bench.state()))
    for _ in range(200):
        skills = some_skills(rng.choice((0, 0.1, 0.3, 0.6)))
        best, scores = bench.best_class(skills)
        lines.append('class {} -> {} {}'.format(show(skills), best, ','.join(map(str, scores))))
    for _ in range(100):
        hero_class, skills = rng.randrange(CLASSES), some_skills(rng.choice((0, 0.1, 0.5)))
        lines.append('lowest {} {} -> {}'.format(hero_class, show(skills), bench.lowest_level(hero_class, skills)))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe skill fixtures'.format(len(lines) - 6))


if __name__ == '__main__':
    main()
