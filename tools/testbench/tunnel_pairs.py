#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the pairs of gates to the underground.

Runs 6e790 whole, with the list of pairs, its sorting (6f390, 6e6a0) and the distances (6ea30)
that it calls. Supplied: the list of the map's gates (the hook on ddbe0 stands for the map) and
the position of each gate (its virtual getter +0x28).

A line of the output: the gates as `level:row:col`, then for each the number of its partner or -.
See decomp/passages.md.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_ECX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

BASE = reference.BASE
# where the part of a gate that knows its place begins
PLACED = 0x60


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.uc = self.o.uc
        self.positions = {}
        self.start = self.o.arena_next
        self.hook(BASE + 0xddbe0, lambda sp: self.ret(sp, self.gates, 0))

    def hook(self, address, handler):
        def run(uc, at, size, _):
            handler(uc.reg_read(UC_X86_REG_ESP))
        self.uc.hook_add(UC_HOOK_CODE, run, begin=address, end=address)

    def alloc(self, size):
        result = self.o.arena_next
        self.o.arena_next += (size + 15) & ~15
        self.uc.mem_write(result, bytes(size))
        return result

    def ret(self, sp, value, pop):
        self.uc.reg_write(UC_X86_REG_EAX, value)
        self.uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        self.uc.reg_write(UC_X86_REG_ESP, sp + 4 + pop)

    def position(self, sp):
        out = self.o.read_word(sp + 4)
        row, col, level = self.positions[self.uc.reg_read(UC_X86_REG_ECX)]
        self.uc.mem_write(out, struct.pack('<4i', row, col, level, 0))
        self.ret(sp, out, 4)

    def pairs(self, gates):
        """The partner of each gate (row, col, level), or None."""
        self.o.arena_next = self.start
        self.positions = {}
        if not hasattr(self, 'getter'):
            self.getter = self.alloc(16)
            self.vtable, self.bases = self.alloc(0x40), self.alloc(0x10)
            self.hook(self.getter, self.position)
            self.o.word(self.vtable + 0x28, self.getter)
            self.o.word(self.bases + 8, PLACED - 0x40)
            self.start = self.o.arena_next
        objects = []
        for gate in gates:
            at = self.alloc(0x80)
            self.o.word(at + 4, 100)  # so many owners that nobody deletes it
            self.o.word(at + 0x40, self.bases)
            self.o.word(at + PLACED, self.vtable)
            self.positions[at + PLACED] = gate
            objects.append(at)
        array = self.alloc(4 * len(objects) + 4)
        for i, at in enumerate(objects):
            self.o.word(array + 4 * i, at)
        self.gates = self.alloc(0x10)
        self.o.word(self.gates + 4, array)
        self.o.word(self.gates + 8, array + 4 * len(objects))
        self.o.call(0x6e790, (0,), callee_pop=False)
        partners = [self.o.read_word(at + 0x58) for at in objects]
        return [objects.index(p) if p else None for p in partners]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=300)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(97)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256, '# gates level:row:col ... -> the partner of each']
    for i in range(args.count):
        # on a small map, so that many distances are equal
        side = rng.choice((4, 8, 20, 150))
        places = [(row, col, level) for level in (0, 1) for row in range(side) for col in range(side)]
        gates = rng.sample(places, rng.randint(1, 14))
        partners = bench.pairs(gates)
        text = ' '.join(f'{level}:{row}:{col}' for row, col, level in gates)
        lines.append(text + ' -> ' + ' '.join('-' if p is None else str(p) for p in partners))
    args.out.write_text('\n'.join(lines) + '\n')
    print(f'{len(lines) - 2} original-exe fixtures')


if __name__ == '__main__':
    main()
