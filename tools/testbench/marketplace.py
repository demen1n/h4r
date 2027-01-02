#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for trading at the marketplace.

Runs the handlers of `t_dialog_marketplace` on an object that holds only the two chosen
materials, the market's factor and the player's purse: 2c6060 (rates and the limit of the
scroll bar), 2c6390 (the scroll bar was moved) and 2c6450 (the button that buys). Fixture
boundaries: everything that writes or shows something (text windows, the scroll bar, buttons)
does nothing, and nobody is told that the purse has changed (3e3e80). See decomp/marketplace.md.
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

WINDOW, PLAYER = 0x7000000, 0x7001000
# The fields of the window.
GET_EACH, GIVE_EACH, FACTOR, MOST = 0xd8, 0xdc, 0xe0, 0x144
BUYING, IS_BUYING, SELLING, IS_SELLING = 0x130, 0x138, 0x198, 0x1a0
OWNER, PURSE = 0x1ac, 0xc8

# What is skipped, by VA, and how many bytes of arguments the callee takes off the stack.
SKIPPED = {
    0x71d190: 0,  # format a text
    0x886a10: 4,  # show a text
    0x6c58b0: 0,  # show a number
    0x83b300: 8,  # limits of the scroll bar
    0x713920: 0,  # load a text
    0x71f1e0: 4,  # show or hide a window
    0x6c6280: 0,  # clear the rates
    0x6c5ab0: 0,  # show what is chosen
    0x4b6c60: 0,  # draw the purse of the map's frame
    0x7e3e80: 0,  # the purse has changed
}


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(WINDOW, 0x2000)
        for address in SKIPPED:
            self.o.uc.hook_add(UC_HOOK_CODE, self.skip, begin=address, end=address)

    def skip(self, uc, address, _size, _data):
        sp = uc.reg_read(UC_X86_REG_ESP)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4 + SKIPPED[address])

    def run(self, factor, sell, buy, count, purse):
        """`count`: so many steps of the scroll bar, or None for as many as there are."""
        o = self.o
        o.uc.mem_write(WINDOW, bytes(0x2000))
        for offset, value in ((OWNER, PLAYER), (FACTOR, factor), (SELLING, sell), (BUYING, buy)):
            o.word(WINDOW + offset, value)
        o.uc.mem_write(WINDOW + IS_SELLING, b'\1')
        o.uc.mem_write(WINDOW + IS_BUYING, b'\1')
        for i, amount in enumerate(purse):
            o.word(PLAYER + PURSE + 4 * i, amount)
        o.call(0x2c6060, this=WINDOW)
        give, get, most = (o.read_word(WINDOW + field) for field in (GIVE_EACH, GET_EACH, MOST))
        count = most if count is None else min(count, most)
        o.call(0x2c6390, (0, count), this=WINDOW)
        o.call(0x2c6450, (0,), this=WINDOW)
        return [give, get, most, count] + [o.read_word(PLAYER + PURSE + 4 * i) for i in range(7)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=600)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(407)
    pairs = [(f, s, b) for f in (2, 3) for s in range(7) for b in range(7) if s != b]
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# factor sell buy, purse (gold wood ore crystal sulfur mercury gems)'
             ' -> give get most count, purse after count steps']
    for i in range(args.count):
        factor, sell, buy = pairs[i % len(pairs)]
        purse = [rng.choice((rng.randint(0, 3000), rng.randint(0, 60000)))] + [rng.randint(0, 90) for _ in range(6)]
        # every pair first with all that can be sold, then with any part of it
        count = None if i < len(pairs) else rng.randint(0, 30)
        answer = bench.run(factor, sell, buy, count, purse)
        lines.append('{} {} {} {} -> {}'.format(factor, sell, buy, ' '.join(map(str, purse)), ' '.join(map(str, answer))))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe trades'.format(args.count))


if __name__ == '__main__':
    main()
