#!/usr/bin/env python3
"""Read what each town may build, and what a building needs, from Buka 3.0.

The game keeps neither in its tables: `493670` builds six lists of requirement objects in
memory. This runs that function whole (only `new` and `delete` answer from the bench) and
walks the objects it leaves. The keywords of the buildings are read from the list at
`57dcf8`, by which the game finds the rows of `table.buildings`.

Output, one building a line: town, number in the game's enum, keyword, requirement
(`-` nothing, `&` and, `|` or, `!` not, numbers of buildings). See decomp/economy.md.
"""
import argparse
import importlib.util
from pathlib import Path

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

TOWNS = ['life', 'order', 'death', 'chaos', 'nature', 'might']
BUILDINGS = 43
ALLOWED, REQUIREMENTS = 0xad04d0, 0xad0500
KEYWORDS, COMMON = 0x97dcf8, 12


class Exe(reference.Original):
    def service(self, uc, address, size, data):
        if address != 0x8ed444:  # dynamic_cast: here the game's own runs on real objects
            super().service(uc, address, size, data)


class Bench:
    def __init__(self, exe):
        self.o = Exe(exe)
        self.o.call(0x493670, callee_pop=False)

    def text(self, address):
        return bytes(self.o.uc.mem_read(address, 64)).split(b'\0')[0].decode('latin1')

    def keywords(self):
        """Town by town: the buildings all towns have, then each town's own."""
        pair = lambda i: (self.o.read_word(KEYWORDS + 8 * i), self.text(self.o.read_word(KEYWORDS + 8 * i + 4)))
        common = dict(pair(i) for i in range(COMMON))
        towns, i = [], COMMON
        while len(towns) < len(TOWNS):
            own = {}
            # the dwellings, 12..19, close each town's list
            while True:
                number, name = pair(i)
                own[number] = name
                i += 1
                if number < 20 and not 12 <= self.o.read_word(KEYWORDS + 8 * i) < 20:
                    break
            towns.append({**common, **own})
        return towns

    def expression(self, address):
        o = self.o
        kind = o.read_word(address) if address else NOTHING
        if kind == NOTHING:
            return '-'
        if kind == NEEDS:
            return str(o.read_word(address + 8))
        if kind == LACKS:
            return f'!{o.read_word(address + 8)}'
        if kind == ALL:
            begin, end = o.read_word(address + 0xc), o.read_word(address + 0x10)
            return '(' + '&'.join(self.expression(o.read_word(at)) for at in range(begin, end, 4)) + ')'
        if kind == ANY:
            return '(' + '|'.join(self.expression(o.read_word(address + at)) for at in (8, 0xc)) + ')'
        raise RuntimeError(f'unknown requirement {kind:#x}')

    def allowed(self, town, building):
        return self.o.read_word(ALLOWED + 8 * town + 4 * (building // 32)) >> building % 32 & 1


# Classes of requirements by their vtable: a building, no such building, all, any of.
NOTHING, NEEDS, LACKS, ALL, ANY = 0x995d9c, 0x995d7c, 0x995ddc, 0x995dfc, 0x995e1c


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('exe', type=Path)
    bench = Bench(parser.parse_args().exe)
    for town, names in enumerate(bench.keywords()):
        for building in range(BUILDINGS):
            if not bench.allowed(town, building):
                continue
            needs = bench.expression(bench.o.read_word(REQUIREMENTS + 4 * (town * BUILDINGS + building)))
            print(TOWNS[town], building, names[building], needs, sep='\t')


if __name__ == '__main__':
    main()
