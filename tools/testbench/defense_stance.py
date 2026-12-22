#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the defense of a combat creature that defends.

Runs the whole getter 1f1a80 (the creature's defense part, vftable VA 0x982430 slot +8:
what the damage ratio 250a60 divides by, before the separate bonus of slot +4) on an object
holding the fixture's defense against melee and shots, the stance flag (+0xa38) and whether
effect 0x1f is on it. The getter's other modifiers (abilities, other effects, the percent
bonus +0xa3c) are absent. See decomp/initiative.md.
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

UNIT, BASES, ABILITIES, EFFECTS, STUB = (0x7000000 + 0x2000 * i for i in range(5))
STANCE_EFFECT = 0x1f


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(UNIT, 0xa000)
        self.effects = ()
        # The virtual bases of the unit: the table at +0x9c, whose entry +8 leads to the
        # part that answers "is this effect on the unit".
        self.o.word(UNIT + 0x9c, BASES)
        self.o.word(BASES + 8, 0x100)
        self.o.word(UNIT + 0x9c + 0x100, EFFECTS)
        self.o.word(EFFECTS + 8, STUB)
        self.o.word(UNIT + 0x98, ABILITIES)
        self.o.word(ABILITIES + 0x68, STUB + 0x10)
        for address in (STUB, STUB + 0x10):
            self.o.uc.mem_write(address, b'\xc3')
            self.o.uc.hook_add(UC_HOOK_CODE, self.answer, begin=address, end=address)

    def answer(self, uc, address, _size, _data):
        sp = uc.reg_read(UC_X86_REG_ESP)
        asked = self.o.read_word(sp + 4)
        uc.reg_write(UC_X86_REG_EAX, int(address == STUB and asked in self.effects))
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 8)

    def run(self, melee, shots, ranged, stance, effect):
        self.effects = (STANCE_EFFECT,) if effect else ()
        self.o.uc.mem_write(UNIT + 0xa40, struct.pack('<ff', melee, shots))
        self.o.uc.mem_write(UNIT + 0xa38, bytes([stance]))
        raw = self.o.call(0x1f1a80, (ranged,), this=UNIT + 0xc20, floating=True)
        return struct.unpack('<I', bytes.fromhex(raw))[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(234)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# <defense against melee> <against shots, f32 bits> <ranged> <defends> <effect 0x1f> -> defense, f32 bits']
    for i in range(400):
        # a creature's tenths of its table defense, or any number
        value = (lambda: rng.randint(1, 80) * 0.1) if i % 2 else (lambda: rng.uniform(0.5, 12))
        bits = [struct.unpack('<I', struct.pack('<f', value()))[0] for _ in range(2)]
        melee, shots = (struct.unpack('<f', struct.pack('<I', b))[0] for b in bits)
        flags = [rng.randint(0, 1) for _ in range(3)]
        answer = bench.run(melee, shots, *flags)
        lines.append('{:08x} {:08x} {} {} {} -> {:08x}'.format(*bits, *flags, answer))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe defense fixtures'.format(len(lines) - 2))


if __name__ == '__main__':
    main()
