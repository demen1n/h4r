#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for what a hero's estates and mining bring a day.

Runs 32d680 whole on an object that holds only the fixture's level and two skills. Fixture
boundaries: "is the hero dead" (virtual +0xb0) answers as the fixture says, and the income
from artifacts (325430) adds nothing. See decomp/economy.md.
"""
import argparse
import importlib.util
import random
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

HERO, VTABLE, STUB, SUM = 0x7000000, 0x7002000, 0x7003000, 0x7003100


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(HERO, 0x4000)
        self.o.word(HERO, VTABLE)
        for dead in (0, 1):  # mov al, dead; ret
            self.o.uc.mem_write(STUB + 16 * dead, b'\xb0' + bytes([dead]) + b'\xc3')
        self.o.uc.hook_add(UC_HOOK_CODE, self.artifacts, begin=0x725430, end=0x725430)

    def artifacts(self, uc, _address, _size, _data):
        sp = uc.reg_read(UC_X86_REG_ESP)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4)

    def run(self, dead, level, estates, mining, day):
        o = self.o
        o.word(VTABLE + 0xb0, STUB + 16 * dead)
        o.word(HERO + 0x6a0, level)
        o.word(HERO + 0x738, estates)
        o.word(HERO + 0x73c, mining)
        o.uc.mem_write(SUM, bytes(28))
        o.call(0x32d680, (day, SUM), this=HERO)
        return [o.read_word(SUM + 4 * i) for i in range(7)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=1200)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(304)
    cases = [(1, 10, 4, 4, 3), (0, 10, -1, -1, 3)]
    # A whole period of a beginner of every mastery, then anybody on any day.
    cases += [(0, 1, m, m, day) for m in range(5) for day in range(1, 61)]
    while len(cases) < args.count:
        cases.append((0, rng.randint(1, 60), rng.randint(-1, 4), rng.randint(-1, 4), rng.randint(1, 400)))
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# dead level estates mining (mastery, -1 none) day (from 0) -> gold wood ore crystal sulfur mercury gems']
    lines += ['{} {} {} {} {} -> {}'.format(*case, ' '.join(map(str, bench.run(*case)))) for case in cases]
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe income fixtures'.format(len(cases)))


if __name__ == '__main__':
    main()
