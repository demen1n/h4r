#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the creatures that charm and diplomacy win over.

The function that makes the two offers (121760, decomp/monster_join.md) needs whole armies and
opens windows, but its arithmetic only uses its stack frame, the level of a hero and two
numbers of a stack. So these stretches run alone, one after another as in the function:

- 121914..121934: what the skills of the enemy's own heroes take away from each offer;
- 121949..12197d and 121a74..121aaa: how much experience the offer may be worth;
- 1219cd..121a2b and 121b51..121bb2: how many creatures of a stack are in it, and what is left
  of the worth.

Supplied values: the powers of the skills, mastery and level of the hero, and the number and
experience of every stack. Which stacks are asked at all is not checked here.
"""
import argparse
import importlib.util
import random
from pathlib import Path

from unicorn.x86_const import (UC_X86_REG_EAX, UC_X86_REG_EBP, UC_X86_REG_EBX, UC_X86_REG_EDI,
                               UC_X86_REG_EIP, UC_X86_REG_ESP)

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

BASE = reference.BASE
FRAME = reference.STACK + 0x8000
HERO = reference.HEAP + 0x6000
STACK_OF_CREATURES = reference.HEAP + 0x7000
METHODS = reference.HEAP + 0x7100
CODE = reference.HEAP + 0x7200


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        # the two methods of a stack that are called: its number, and the experience of one
        self.o.uc.mem_write(CODE, bytes.fromhex('8b4110c3'))  # mov eax, [ecx + 0x10]; ret
        self.o.uc.mem_write(CODE + 0x10, bytes.fromhex('8b4114c20400'))  # mov eax, [ecx + 0x14]; ret 4
        self.o.word(METHODS + 0x40, CODE)
        self.o.word(METHODS + 0x2c, CODE + 0x10)
        self.o.word(STACK_OF_CREATURES, METHODS)

    def run(self, start, ends, **registers):
        """Execute one stretch in the frame, up to the first of `ends`."""
        uc = self.o.uc
        names = {'eax': UC_X86_REG_EAX, 'ebx': UC_X86_REG_EBX, 'edi': UC_X86_REG_EDI}
        uc.reg_write(UC_X86_REG_ESP, FRAME)
        for name, value in registers.items():
            uc.reg_write(names[name], value & 0xffffffff)
        # stop wherever one of the ends comes first
        at = BASE + start
        for _ in range(100):
            uc.emu_start(at, 0, count=1)
            at = uc.reg_read(UC_X86_REG_EIP)
            if at in [BASE + end for end in ends] and uc.reg_read(UC_X86_REG_ESP) == FRAME:
                return at - BASE
        raise RuntimeError('the stretch has no end')

    def resistance(self, charm, diplomacy):
        """Against charm and against diplomacy."""
        self.run(0x121914, [0x121934], eax=diplomacy, edi=charm)
        return self.o.read_word(FRAME + 0x18), self.o.read_word(FRAME + 0x20)

    def worth(self, charm, mastery, level):
        self.o.word(HERO + 0x6a0, level)
        stretch = (0x121949, [0x12197d]) if charm else (0x121a74, [0x121aaa])
        self.run(*stretch, eax=mastery, edi=HERO)
        return self.o.uc.reg_read(UC_X86_REG_EBX)

    def creatures(self, charm, power, resistance, worth, count, experience):
        self.o.word(STACK_OF_CREATURES + 0x10, count)
        self.o.word(STACK_OF_CREATURES + 0x14, experience)
        self.o.word(FRAME + (0x38 if charm else 0x24), power)
        self.o.word(FRAME + (0x18 if charm else 0x20), resistance)
        # the first end: some creatures come; the second: none do
        ends = [0x121a19, 0x121a2b] if charm else [0x121b9d, 0x121bb2]
        end = self.run(0x1219cd if charm else 0x121b51, ends, ebx=worth, edi=STACK_OF_CREATURES)
        taken = self.o.uc.reg_read(UC_X86_REG_EBP) if end == ends[0] else 0
        return taken, self.o.uc.reg_read(UC_X86_REG_EBX)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=1200)
    args = parser.parse_args()
    bench = Bench(args.exe)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# charm|diplomacy, power, mastery (-1: no skill), level, charm and diplomacy of the enemy,',
             '# count:experience of three stacks -> resistance, worth at first, creatures of each stack, worth left']
    rng = random.Random(82)
    while len(lines) < args.count + 3:
        charm = rng.random() < 0.5
        enemy = (rng.choice((0, 0, 15, 20, 25, 30, 35, 40)), rng.choice((0, 0, 30, 40, 50, 60, 70, 80)))
        resistance = bench.resistance(*enemy)[0 if charm else 1]
        mastery = rng.randint(-1, 4)
        # the skill and what artifacts add to it; 0 without both
        power = (15 + 5 * mastery) * (1 if charm else 2) if mastery >= 0 else 0
        power += rng.choice((0, 0, 5, 10, 15, 20))
        if power <= resistance:
            continue  # the function makes no such offer
        level = rng.choice((1, 2, 3, 5, 7, 10, 14, 19, 25, 33, 60))
        worth = first = bench.worth(charm, mastery, level)
        stacks, taken = [], []
        for _ in range(3):
            count, experience = rng.choice((1, 3, 9, 30, 100, 400, 2500)), rng.choice((10, 23, 47, 104, 350, 1600, 4000))
            count += rng.randint(0, count)
            stacks.append(f'{count}:{experience}')
            number, worth = bench.creatures(charm, power, resistance, worth, count, experience)
            taken.append(number)
        lines.append('{} {} {} {} {} {} {} -> {} {} {} {}'.format(
            'charm' if charm else 'diplomacy', power, mastery, level, *enemy, ' '.join(stacks),
            resistance, first, ' '.join(map(str, taken)), worth))
    args.out.write_text('\n'.join(lines) + '\n')
    print(f'{len(lines) - 3} original-exe fixtures')


if __name__ == '__main__':
    main()
