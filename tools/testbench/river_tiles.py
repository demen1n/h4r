#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for which tiles of the adventure map count as water.

Executes, whole, the function everybody on the map asks about a tile (5340,
decomp/movement.md): the zones of armies, the search for a way and the walk.

Fixture boundary: the tile and its list of transitions are synthetic. The codes of the
masks come from the file transition.Transitions in the game; here every code of digits
0..3 and the four of a corner alone are given to it instead, so that a vector names the code
and not a position in the file.
"""
import argparse
import importlib.util
import itertools
import random
import struct
from pathlib import Path

from unicorn.x86_const import UC_X86_REG_EAX

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

HEAP = 0x7000000
TILE, LIST, ITEMS, MASKS = HEAP, HEAP + 0x100, HEAP + 0x200, HEAP + 0x1000
MASK_SETS, MASKS_ARE_READ = 0xad26a0, 0xad2928
MASK_SET = 15  # any will do: in the game all sets have the same codes in the same order
WATER, GRASS, RIVER, TERRAINS = 0, 1, 9, 19
CODES = [int(''.join(map(str, digits))) for digits in itertools.product(range(4), repeat=4)][1:] + [4, 40, 400, 4000]


class Bench:
    def __init__(self, exe):
        self.o = o = reference.Original(exe)
        o.uc.mem_map(HEAP, 0x10000)
        o.uc.mem_write(MASKS_ARE_READ, b'\1')
        o.word(MASK_SETS + 32 * MASK_SET + 4, MASKS)
        for i, code in enumerate(CODES):
            o.word(MASKS + 12 * i, code)

    def is_land(self, terrain, transitions, other_bits=0):
        o = self.o
        o.word(TILE, terrain | other_bits)
        o.word(TILE + 4, LIST)
        o.word(LIST + 8, ITEMS)
        o.word(LIST + 12, ITEMS + 4 * len(transitions))
        for i, (over, code) in enumerate(transitions):
            o.word(ITEMS + 4 * i, over | CODES.index(code) << 6 | MASK_SET << 15)
        o.call(0x5340, (), this=TILE)
        return o.uc.reg_read(UC_X86_REG_EAX) & 0xff


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(51)
    cases = [(t, []) for t in range(TERRAINS)]
    # what lies over a tile matters only on water and rivers, and only if it is land
    cases += [(t, [(over, 3333)]) for t in (WATER, GRASS, RIVER) for over in range(TERRAINS)]
    cases += [(t, [(GRASS, code)]) for t in (WATER, RIVER) for code in CODES]
    for _ in range(600):
        parts = [(rng.choice((WATER, GRASS, GRASS, 3, RIVER)), rng.choice(CODES)) for _ in range(rng.choice((2, 2, 3)))]
        cases.append((rng.choice((WATER, RIVER)), parts))
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# 5340: terrain | terrain and mask code of each transition; ... -> 1 if the tile counts as land']
    for terrain, transitions in cases:
        land = bench.is_land(terrain, transitions)
        # the subtype and the road beside the terrain don't matter
        if land != bench.is_land(terrain, transitions, 0xe0):
            raise RuntimeError('a road changes the answer')
        lines.append('{} | {} -> {}'.format(terrain, '; '.join('{} {}'.format(*t) for t in transitions), land))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe fixtures of water and land'.format(len(cases)))


if __name__ == '__main__':
    main()
