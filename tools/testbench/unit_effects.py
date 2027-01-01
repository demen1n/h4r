#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the numbers that effects change on a battle unit.

Executes the real getters of a combat unit whole: attack (1edd20), defense (1f1a80),
highest and lowest damage (1edcc0, 1edb70), speed (1ed620), luck (1efb00) and resistance
to a school of magic (40c8c0), with the influence of heroes, the ground under the unit and
a tower of a castle around it. Fixture boundaries: the numbers of the army member (its
virtual slots), "has this effect" (virtual +8 of the virtual base) and "has this ability"
(+0x68) answer from the fixture; the school of a spell (465030) is the fixture's.
See decomp/after_hit.md.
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

HEAP = 0x7000000
UNIT, MEMBER, FIELD, TABLES = HEAP, HEAP + 0x2000, HEAP + 0x3000, HEAP + 0x4000
STATS, VB = UNIT + 0x98, 0x100
SCHOOL_OF = reference.BASE + 0x465030
# Every effect the getters ask about.
EFFECTS = [0x00, 0x01, 0x07, 0x09, 0x0a, 0x0d, 0x17, 0x1f, 0x21, 0x22, 0x30, 0x32, 0x33, 0x37, 0x3a, 0x46,
           0x4b, 0x66, 0x68, 0x69, 0x6d, 0x72, 0x73, 0x78, 0x79, 0x80, 0x8d, 0x92, 0x97, 0x99, 0xb9]
WARDS = [0x22, 0x10, 0x0a, 0x3f]
SEA_BONUS = 0x3a


def signed(value):
    return value - (1 << 32) if value >= 1 << 31 else value


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(HEAP, 0x5000)
        self.school = 0
        self.o.uc.hook_add(UC_HOOK_CODE, self.answer_school, begin=SCHOOL_OF, end=SCHOOL_OF)

    def answer_school(self, uc, _address, _size, _data):
        sp = uc.reg_read(UC_X86_REG_ESP)
        uc.reg_write(UC_X86_REG_EAX, self.school)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4)

    def bits(self, rva, args, this):
        return struct.unpack('<I', bytes.fromhex(self.o.call(rva, args, this=this, floating=True)))[0]

    def run(self, attack, defense, low, high, speed, own, school, stance, around, wards, effects):
        aura_attack, aura_defense, aura_speed, aura_luck, cover, mired, at_sea, in_tower = around
        o, uc = self.o, self.o.uc
        uc.mem_write(HEAP, bytes(0x5000))
        self.school = school
        stats_vt, vbtable, effects_vt, member_vt = (TABLES + 0x200 * i for i in range(4))
        o.word(STATS, stats_vt)
        o.word(stats_vt + 0x68, o.lookup(0, wards))
        o.word(STATS + 4, vbtable)
        o.word(vbtable + 8, VB)
        o.word(STATS + 4 + VB, effects_vt)
        o.word(effects_vt + 8, o.lookup(1, effects))
        o.word(STATS + 0xc, MEMBER)
        o.word(MEMBER + 8, member_vt)
        o.word(member_vt + 0x20, o.accessor(0, high, pop=0))
        o.word(member_vt + 0x24, o.accessor(1, low, pop=0))
        o.word(member_vt + 0x34, o.accessor(2, 0, pop=0))
        o.word(member_vt + 0x44, o.accessor(3, attack, floating=True))
        o.word(member_vt + 0x54, o.accessor(4, speed, pop=0))
        o.word(member_vt + 0x68, o.lookup(2, []))
        o.word(STATS + 0x980, FIELD)
        o.word(STATS + 0x14, own)
        uc.mem_write(UNIT + 0xa40, struct.pack('<ff', defense, defense))
        uc.mem_write(UNIT + 0xa38, bytes([stance]))
        for field, value in ((0xb64, aura_attack), (0xa3c, aura_defense), (0xc00, aura_speed), (0xacc, aura_luck),
                             (0xc04, 25 * cover)):
            o.word(UNIT + field, value)
        uc.mem_write(UNIT + 0xa4e, bytes([mired]))
        uc.mem_write(FIELD + 0x36c, bytes([at_sea]))
        uc.mem_write(UNIT + 0x9bc, bytes([in_tower]))
        numbers = [self.bits(0x1edd20, (r,), STATS) for r in (0, 1)]
        numbers += [self.bits(0x1f1a80, (r,), UNIT + 0xc20) for r in (0, 1)]
        ints = [signed(int(o.call(rva, args, this=STATS))) for rva, args in (
            (0x1edb70, ()), (0x1edcc0, ()), (0x1ed620, ()), (0x1efb00, ()), (0xc8c0, (1,)))]
        return ' '.join(['{:08x}'.format(n) for n in numbers] + [str(i) for i in ints])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(221)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# attack defense (table) low high speed resistance school stance '
             'aura(attack% defense% speed luck) cover mired sea tower abilities effects (hex) ->',
             '# attack melee, shot; defense melee, shot (f32 bits); low high speed luck resistance']
    sets = [[]] + [[e] for e in EFFECTS] + [rng.sample(EFFECTS, rng.randint(2, 9)) for _ in range(500)]
    for effects in sets:
        attack, defense, low = rng.randint(1, 60), rng.randint(1, 60), rng.randint(1, 60)
        high, speed = low + rng.randint(0, 40), rng.randint(1, 14)
        own, school, stance = rng.choice([0, 30, 50, 75, 100]), rng.randint(0, 5), rng.randint(0, 1)
        wards = [w for w in WARDS if rng.random() < (0.05 if w == 0x3f else 0.3)]
        # Every other case has heroes and special ground around the unit.
        around = (0,) * 8
        if len(lines) % 2:
            # Every third of those is in a tower: no more random numbers, the rest stays as it was.
            around = (rng.randint(0, 5) * 10, rng.randint(0, 5) * 10, rng.randint(0, 5), rng.randint(0, 5),
                      rng.randint(0, 1), rng.randint(0, 1), rng.randint(0, 1), int(len(lines) % 3 == 0))
            wards += [SEA_BONUS] * around[6]
        answer = bench.run(attack * 0.1, defense * 0.1, low, high, speed, own, school, stance, around, wards, effects)
        ids = [','.join('{:x}'.format(e) for e in group) or '-' for group in (wards, effects)]
        lines.append(' '.join(map(str, (attack, defense, low, high, speed, own, school, stance, *around, *ids)))
                     + ' -> ' + answer)
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe unit effect fixtures'.format(len(sets)))


if __name__ == '__main__':
    main()
