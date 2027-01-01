#!/usr/bin/env python3
"""Record what every artifact of Buka 3.0 does, as the exe itself sets it up.

Executes the static initializer 259250, which makes a list of effect objects for each
artifact, then asks each object for its kind (virtual +0xc) and reads its fields. Fixture
boundary: the spell records (4643a0) come from table.Spells, converted with h4d_table.py;
only level, cost, school and the flags of spells.rs are filled, so the lists of spells that
books choose by other flags are not recorded. See decomp/artifacts.md.
"""
import argparse
import importlib.util
import re
import struct
from pathlib import Path

from unicorn import UC_HOOK_CODE
from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

SOURCES = Path(__file__).resolve().parents[2] / 'crates/h4-rules/src'
LISTS, LIST_COUNT = 0xab7e40, 217
SPELL_RECORD, ATEXIT = 0x8643a0, 0x8ed013
TREE_NIL = 0xa9a45c
RECORDS = 0x7100000
SCHOOLS = ['life', 'order', 'death', 'chaos', 'nature', 'might']
SET = 0x3b
HAS_STRENGTH = 0x10000  # the loader sets it where "Base" is above 0 (464a34)


def signed(value):
    return value - (1 << 32) if value >> 31 else value


class Bench:
    def __init__(self, exe, spells):
        class Original(reference.Original):
            def service(self, uc, address, size, data):
                if address != SPELL_RECORD:  # answered by the hook below
                    super().service(uc, address, size, data)

        self.o = Original(exe)
        self.o.uc.mem_map(RECORDS, 0x20000)
        for spell, (level, cost, school, flags) in spells.items():
            at = RECORDS + 0x100 * spell
            for offset, value in ((0x20, level), (0x24, cost), (0x38, school), (0x3c, flags)):
                self.o.word(at + offset, value)
        hook = self.o.uc.hook_add
        hook(UC_HOOK_CODE, lambda *_: self.answer(0), begin=ATEXIT, end=ATEXIT)
        hook(UC_HOOK_CODE, lambda *_: self.answer(RECORDS + 0x100 * self.argument()),
             begin=SPELL_RECORD, end=SPELL_RECORD)

    def argument(self):
        return self.o.read_word(self.o.uc.reg_read(UC_X86_REG_ESP) + 4)

    def answer(self, value):
        uc = self.o.uc
        sp = uc.reg_read(UC_X86_REG_ESP)
        uc.reg_write(UC_X86_REG_EAX, value)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4)

    def words(self, begin, end):
        return [self.o.read_word(at) for at in range(begin, end, 4)]

    def spells(self, tree):
        """The numbers in a std::set<t_spell> of MSVC 6, in order."""
        nil = self.o.read_word(TREE_NIL)

        def walk(node):
            if node in (0, nil):
                return []
            left, _, right, value = self.words(node, node + 16)
            return walk(left) + [value] + walk(right)
        return walk(self.o.read_word(self.o.read_word(tree) + 4))

    def effect(self, at):
        """kind, who, value and what else the kind has; then the effects of a set."""
        word = self.o.read_word
        kind = int(self.o.call(word(word(at) + 0xc) - reference.BASE, this=at))
        who, value = signed(word(at + 8)), signed(word(at + 12))
        flags = list(self.o.uc.mem_read(at + 0x10, 2))
        inner = []
        if kind in (0x00, 0x0a, 0x0b, 0x37):    # melee and ranged, or land and sea
            extra = flags
        elif kind == 0x09:                      # flags, per level: numerator / denominator, element
            extra = flags + [word(at + o) for o in (0x14, 0x1c, 0x18)]
        elif kind == 0x07:                      # by creature level
            extra = self.words(at + 0x10, at + 0x20)
        elif kind == 0x12:                      # by material
            extra = self.words(at + 0x10, at + 0x2c)
        elif kind == 0x2d:                      # spells that are stronger
            extra = self.spells(at + 0x14)
        elif kind == 0x2f:                      # percent, spells that cost more or less
            extra = [word(at + 0x20)] + self.spells(at + 0x14)
        elif kind == 0x11:
            extra = self.spells(at + 0x14)
        elif kind in (0x04, 0x14, 0x2b, 0x32, 0x38):  # a spell, a skill, an ability
            extra = [word(at + 0x10)]
        elif kind == 0x31:                      # spell; melee, ranged
            extra = [word(at + 0x10)] + list(self.o.uc.mem_read(at + 0x14, 2))
        elif kind == SET:
            extra = self.words(word(at + 0x14), word(at + 0x18))
            inner = [self.effect(e)[0] for e in self.words(word(at + 0x24), word(at + 0x28))]
        else:
            extra = []
        return (kind, who, value, extra), inner

    def artifacts(self):
        result = reference.HEAP + 0x500
        self.o.call(0x259250, (result,), callee_pop=False)
        out = {}
        for i in range(LIST_COUNT):
            _, effects, artifact = self.words(LISTS + 12 * i, LISTS + 12 * i + 12)
            pointers = self.words(self.o.read_word(effects + 0xc), self.o.read_word(effects + 0x10))
            out[artifact] = [self.effect(e) for e in pointers]
        return out


def read_spells(path):
    """level, cost, school and flags of each spell from the table, by its number in the exe."""
    source = (SOURCES / 'spells.rs').read_text()
    keywords = re.findall(r'"([^"]+)"', re.search(r'KEYWORDS: \[&str; 218\] = \[(.*?)\];', source, re.S).group(1))
    bits = {name: int(value.replace('_', ''), 16) for name, value in
            re.findall(r'pub const (\w+): u32 = (0x[0-9a-fA-F_]+);', (SOURCES / 'effects.rs').read_text())}
    columns = [(title, bits[name]) for title, name in re.findall(r'\("([^"]+)", flag::(\w+)\)', source)]
    rows = [line.split('\t') for line in path.read_text(encoding='utf-8').splitlines()]
    titles = [t.strip().lower() for t in rows[1]]
    flags = [(titles.index(title.lower()), bit) for title, bit in columns]
    numbers = {k.lower(): i for i, k in enumerate(keywords)}
    out = {}
    for row in rows[2:]:
        if row[0].lower() in numbers:
            row += [''] * (len(titles) - len(row))
            school = row[5].lower()
            out[numbers[row[0].lower()]] = (
                int(row[3] or 0), int(row[4] or 0), SCHOOLS.index(school) if school in SCHOOLS else 0xffffffff,
                sum(bit for column, bit in flags if row[column].strip()) + (HAS_STRENGTH if int(row[6] or 0) > 0 else 0))
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--spells', type=Path, required=True, help='table.Spells as TSV')
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    lines = ['# What artifacts do: tools/testbench/artifact_effects.py, see decomp/artifacts.md',
             '# artifact, 1 if only the whole set gives it, kind (hex), who, value, the rest by kind']
    for artifact, effects in sorted(Bench(args.exe, read_spells(args.spells)).artifacts().items()):
        for effect, inner in effects:
            for in_set, (kind, who, value, extra) in [(0, effect)] + [(1, e) for e in inner]:
                rest = ' '.join(str(signed(x)) for x in extra) or '-'
                lines.append('{}\t{}\t{:x}\t{}\t{}\t{}'.format(artifact, in_set, kind, who, value, rest))
    args.out.write_text('\n'.join(lines) + '\n')
    print(len(lines) - 2, 'effects')


if __name__ == '__main__':
    main()
