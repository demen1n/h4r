#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for a hero's numbers in battle.

Runs the real methods of t_hero through its real vftables (VA 0x989310 the object,
0x989298 its +8 part, 0x989288 the defense part at +0x7f4) on an object that holds only
the fixture's level, skills and permanent bonuses. Fixture boundaries: the sums over the
artifacts (725340 with the property number, 324e60, 324f20) and "an artifact gives this
ability" (326610) return the fixture's numbers, and "is this spell on the hero" (virtual
+0xb8) answers no. See decomp/hero_stats.md.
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

HERO, VTABLE, STUB = 0x7000000, 0x7002000, 0x7003000
PART, DEFENSE = HERO + 8, HERO + 0x7f4
ABILITIES = 0x56
# Artifact property numbers 725340 is asked for.
HIT_POINTS, SPELL_POINTS, SPEED = 0x10, 0x19, 0x2a


def signed(value):
    return value - (1 << 32) if value >= 1 << 31 else value


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        uc = self.o.uc
        uc.mem_map(HERO, 0x4000)
        # The object's own vftable, with "is this spell on the hero" answering no.
        uc.mem_write(VTABLE, bytes(uc.mem_read(0x989310, 67 * 4)))
        uc.mem_write(STUB, b'\x31\xc0\xc2\x04\x00')  # xor eax, eax; ret 4
        self.o.word(VTABLE + 0xb8, STUB)
        for address in (0x725340, 0x724e60, 0x724f20, 0x726610):
            uc.hook_add(UC_HOOK_CODE, self.artifacts, begin=address, end=address)

    def artifacts(self, uc, address, _size, _data):
        sp = uc.reg_read(UC_X86_REG_ESP)
        argument = self.o.read_word(sp + 8)
        if address == 0x725340:
            result = self.sums[argument]
        elif address == 0x726610:
            result = int(argument in self.given)
        else:
            result = self.values[(address == 0x724f20, bool(argument & 0xff))]
        uc.reg_write(UC_X86_REG_EAX, result & 0xffffffff)
        uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4)

    def method(self, part, slot):
        return self.o.read_word(self.o.read_word(part) + slot) - reference.BASE

    def ask(self, part, slot, *args):
        return signed(int(self.o.call(self.method(part, slot), args, this=part)))

    def ask_float(self, part, slot, ranged):
        """The answer as the game stores it, a 32-bit float; returned as its bits."""
        raw = self.o.call(self.method(part, slot), (ranged,), this=part, floating=True)
        return struct.unpack('<I', bytes.fromhex(raw))[0]

    def run(self, level, bonuses, skills, sums, values, given):
        o = self.o
        self.sums, self.values, self.given = sums, values, given
        o.uc.mem_write(HERO, bytes(0x900))
        o.word(HERO, VTABLE)
        o.word(PART, 0x989298)
        o.word(DEFENSE, 0x989288)
        for offset, value in zip((0x18, 0x20, 0x28, 0x2c), bonuses):
            o.word(HERO + offset, value)
        o.word(HERO + 0x6a0, level)
        for i in range(36):
            o.word(HERO + 0x6f0 + 4 * i, skills.get(i, -1))
        out = [self.ask(PART, slot) for slot in (0x30, 0x24, 0x20, 0x54, 0x4c, 0x3c)]
        floats = [self.ask_float(part, slot, ranged)
                  for part, slot in ((PART, 0x44), (DEFENSE, 8), (PART, 0x28)) for ranged in (0, 1)]
        abilities = [a for a in range(ABILITIES) if self.ask(PART, 0x68, a) & 0xff]
        return out, floats, abilities


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=600)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(71)
    cases = []
    # Every mastery of the three skills the numbers depend on, one at a time.
    for skill in (1, 12, 13, 21, 24, 27, 30, 33):
        for mastery in range(5):
            cases.append((1, (0, 0, 0, 0), {skill: mastery}, (0, 0, 0), (0, 0, 0, 0), []))
    for level in list(range(1, 41)) + [100]:
        cases.append((level, (0, 0, 0, 0), {}, (0, 0, 0), (0, 0, 0, 0), []))
    cases.append((1, (0, 0, 0, 0), {}, (0, 0, 0), (0, 0, 0, 0), [0x33]))
    while len(cases) < args.count:
        plain = rng.random() < 0.4
        some = (lambda lo, hi: 0) if plain else rng.randint
        cases.append((rng.randint(1, 60), tuple(some(-12, 30) for _ in range(4)),
                      {s: rng.randint(0, 4) for s in range(36) if rng.random() < 0.35},
                      (some(-50, 100), some(-60, 100), some(-10, 10)),
                      tuple(some(-150, 200) for _ in range(4)),
                      [] if plain else sorted(rng.sample(range(ABILITIES), rng.randint(0, 3)))))
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# level attack,defense,speed,spell_points(bonuses) skill:mastery,.. '
             'hp%,spell_points,speed(artifacts) attack_melee,attack_ranged,defense_melee,defense_ranged(artifacts) '
             'abilities(artifacts, hex) -> hp low high speed shots spell_points | attack melee,ranged '
             'defense melee,ranged reduction melee,ranged (f32 bits) | abilities (hex)']
    for level, bonuses, skills, sums, values, given in cases:
        table = {HIT_POINTS: sums[0], SPELL_POINTS: sums[1], SPEED: sums[2]}
        by_call = {(False, False): values[0], (False, True): values[1],
                   (True, False): values[2], (True, True): values[3]}
        out, floats, abilities = bench.run(level, bonuses, skills, table, by_call, given)
        lines.append('{} {} {} {} {} {} -> {} | {} | {}'.format(
            level, ','.join(map(str, bonuses)),
            ','.join('{}:{}'.format(*s) for s in sorted(skills.items())) or '-',
            ','.join(map(str, sums)), ','.join(map(str, values)),
            ','.join('{:x}'.format(a) for a in given) or '-',
            ' '.join(map(str, out)), ' '.join('{:08x}'.format(f) for f in floats),
            ','.join('{:x}'.format(a) for a in abilities)))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe hero fixtures'.format(len(cases)))


if __name__ == '__main__':
    main()
