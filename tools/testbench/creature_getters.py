#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for a creature's attack and defense bonus.

Runs the real getters of a creature stack: the attack (23d1b0) and the defense bonus
(23d2e0). Fixture boundaries: the creature's table record (255370) holds only the
fixture's attack, and "has this ability" (virtual +0x68) answers from the fixture's list.
See decomp/damage.md.
"""
import argparse
import importlib.util
import struct
from itertools import product
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

CREATURE, VTABLE, HAS_ABILITY, RECORD = 0x7000000, 0x7001000, 0x7002000, 0x7003000
RANGED, NORMAL_MELEE, INSUBSTANTIAL, SKELETAL = 0x33, 0x2f, 0x21, 0x3e


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(CREATURE, 0x4000)
        self.o.word(CREATURE, VTABLE)
        self.o.word(VTABLE + 0x68, HAS_ABILITY)
        self.abilities = ()
        for address in (HAS_ABILITY, reference.BASE + 0x255370):
            self.o.uc.hook_add(UC_HOOK_CODE, self.answer, begin=address, end=address)

    def answer(self, uc, address, _size, _data):
        sp = uc.reg_read(UC_X86_REG_ESP)
        if address == HAS_ABILITY:  # its argument is popped by the callee
            result, pop = int(self.o.read_word(sp + 4) in self.abilities), 8
        else:
            result, pop = RECORD, 4
        uc.reg_write(UC_X86_REG_EAX, result)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + pop)

    def bits(self, rva, ranged, this):
        raw = self.o.call(rva, (ranged,), this=this, floating=True)
        return struct.unpack('<I', bytes.fromhex(raw))[0]

    def run(self, attack, abilities, ranged):
        self.abilities = abilities
        self.o.uc.mem_write(RECORD + 0x54, struct.pack('<f', attack * 0.1))
        return (self.bits(0x23d1b0, ranged, CREATURE), self.bits(0x23d2e0, ranged, CREATURE + 0xa4))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench = Bench(args.exe)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# attack(table) ranged abilities(hex) -> attack bonus (f32 bits)']
    for attack, ranged, mask in product((1, 7, 13, 20, 37, 60), (0, 1), range(16)):
        abilities = [a for i, a in enumerate((RANGED, NORMAL_MELEE, INSUBSTANTIAL, SKELETAL)) if mask >> i & 1]
        offense, bonus = bench.run(attack, abilities, ranged)
        lines.append('{} {} {} -> {:08x} {:08x}'.format(
            attack, ranged, ','.join('{:x}'.format(a) for a in abilities) or '-', offense, bonus))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe creature fixtures'.format(len(lines) - 2))


if __name__ == '__main__':
    main()
