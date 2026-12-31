#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the directions of wandering neutral armies.

The search of a wanderer (810e0, decomp/neutral_turn.md) needs the whole adventure map,
but three stretches in the middle of it only use its stack frame, so they run alone:

- 8138e..8141c: the direction (0..7) of a tile seen from the army;
- 81488..814d3: whether the tile is about in the direction the army goes in;
- 818e4..819e7: which direction it takes next, from the number of tiles in each.

Supplied values: the offset of the tile, the direction, the eight numbers and the state of
the global generator. The angle constants are computed by the exe's own initializers.
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import (UC_X86_REG_EAX, UC_X86_REG_EDI, UC_X86_REG_EIP, UC_X86_REG_ESI,
                               UC_X86_REG_ESP)

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

BASE = reference.BASE
FRAME = reference.STACK + 0x8000
ZEROES = reference.HEAP + 0x6000  # stands for the map objects the stretches read and ignore
RESULT = reference.HEAP + 0x7000
SEED = 0xac2018
TOO_FAR_ASIDE = BASE + 0x818c5


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        # pi / 4, 3 pi / 4, pi / 2, 2 pi, 0.49 pi, and from them the angle of each direction
        for initializer in (0x78ab0, 0x78ad0, 0x78af0, 0x78b10, 0x78b20, 0x78b40):
            self.o.call(initializer)
        self.o.uc.hook_add(UC_HOOK_CODE, lambda uc, *_: uc.emu_stop(), begin=TOO_FAR_ASIDE, end=TOO_FAR_ASIDE)

    def run(self, start, end, **registers):
        """Execute one stretch in the frame; returns the address where it ended."""
        uc = self.o.uc
        uc.reg_write(UC_X86_REG_ESP, FRAME)
        for name, value in registers.items():
            uc.reg_write({'eax': UC_X86_REG_EAX, 'esi': UC_X86_REG_ESI, 'edi': UC_X86_REG_EDI}[name], value)
        uc.emu_start(BASE + start, BASE + end, timeout=10_000_000)
        if uc.reg_read(UC_X86_REG_ESP) != FRAME:
            raise RuntimeError('stack imbalance')
        at = uc.reg_read(UC_X86_REG_EIP)
        if at not in (BASE + end, TOO_FAR_ASIDE):
            raise RuntimeError(f'stopped at {at:x}')
        return at

    def direction(self, rows, cols):
        self.o.word(FRAME + 0x14, cols)
        self.o.word(FRAME + 0x30, rows)
        self.run(0x8138e, 0x8141c, eax=0, esi=ZEROES, edi=ZEROES)
        return self.o.read_word(FRAME + 0x14)

    def is_ahead(self, heading):
        """Of the tile that direction() looked at last: its angle is still in the frame."""
        return self.run(0x81488, 0x814d3, eax=heading) == BASE + 0x814d3

    def widest(self, seed, room):
        self.o.arena_next = reference.ARENA
        self.o.word(SEED, seed)
        self.o.word(FRAME + 0x1f4, RESULT)
        self.o.uc.mem_write(FRAME + 0x130, struct.pack('<8i', *room))
        self.run(0x818e4, 0x819e7, edi=0)
        return self.o.read_word(RESULT), self.o.read_word(SEED)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=600)
    args = parser.parse_args()
    bench = Bench(args.exe)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# D rows cols -> direction, then for each direction whether the tile is ahead (all tiles in sight)',
             '# W seed, tiles in each direction -> the next direction, state of the generator']
    for rows in range(-6, 7):
        for cols in range(-6, 7):
            if 0 < rows * rows + cols * cols <= 36:
                direction = bench.direction(rows, cols)
                ahead = ''.join(str(int(bench.is_ahead(d))) for d in range(8))
                lines.append(f'D {rows} {cols} -> {direction} {ahead}')
    rng = random.Random(78)
    for i in range(args.count):
        # few tiles, so that ties are common, up to what is in sight
        most = rng.choice((1, 4, 8, 14, 20))
        room = [rng.randint(0, most) for _ in range(8)]
        if i % 6 == 0:
            room[0] = most + 1  # the case in which the exe forgets the largest number
        seed = rng.getrandbits(32)
        lines.append('W {} {} -> {} {}'.format(seed, ' '.join(map(str, room)), *bench.widest(seed, room)))
    args.out.write_text('\n'.join(lines) + '\n')
    print(f'{len(lines) - 3} original-exe fixtures')


if __name__ == '__main__':
    main()
