#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for what floats in the sea of a map.

Executes, whole, the constructor of flotsam (31ad60), which decides what is in it, and the
function that fills a sea chest when the game starts (69330), from a given state of the global
generator. Fixture boundaries: the constructors of the base classes are skipped, and the
artifact of a chest isn't drawn (4d9920 is asked for one, that is all). See
decomp/sea_finds.md.
"""
import argparse
import importlib.util
import random
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

OBJECT = 0x7000000
GENERATOR = 0xac2018
ARTIFACT = 77


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(OBJECT, 0x1000)
        self.level = None
        for address, pop in ((0x411cf0, 8), (0x4f2950, 8), (0x4d9920, 4)):
            self.o.uc.hook_add(UC_HOOK_CODE, self.skip, pop, begin=address, end=address)

    def skip(self, uc, address, _size, pop):
        sp = uc.reg_read(UC_X86_REG_ESP)
        if address == 0x4d9920:
            self.level = self.o.read_word(sp + 4)
            uc.reg_write(UC_X86_REG_EAX, ARTIFACT)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4 + pop)

    def start(self, seed):
        self.o.uc.mem_write(OBJECT, bytes(0x200))
        self.o.word(GENERATOR, seed)
        self.level = None

    def flotsam(self, seed):
        self.start(seed)
        # the 1: the object is complete, not a part of a bigger one
        self.o.call(0x31ad60, (0, 1), this=OBJECT)
        return '{} {}'.format(self.o.read_word(OBJECT + 0x48), self.o.read_word(OBJECT + 0x4c))

    def chest(self, seed):
        self.start(seed)
        self.o.call(0x69330, (0,), this=OBJECT)
        gold = self.o.read_word(OBJECT + 0x48)
        if gold == 0:
            assert self.o.read_word(OBJECT + 0x4c) == ARTIFACT
            return 'artifact {}'.format(self.level)
        return 'gold {}'.format(gold)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=200, help='of each kind')
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(471)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# flotsam seed -> gold wood; chest seed -> what (the level of an artifact)']
    for kind, run in (('flotsam', bench.flotsam), ('chest', bench.chest)):
        for _ in range(args.count):
            seed = rng.getrandbits(32)
            lines.append('{} {} -> {}'.format(kind, seed, run(seed)))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe fixtures'.format(2 * args.count))


if __name__ == '__main__':
    main()
