#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for a shooter's threat list (1f64c0, 1f6130).

The battlefield's threat map (10d200) keeps, per creature, a record built by
1f64c0: the creatures that threaten it where it stands. Its count (+8) is what
"can shoot" (170780, 170800) and the shot back read. This executes 1f64c0 whole
with its calls: the per-creature test 1f6130, "can act" (155ea0), the footprint
center (f100), the x87 distance and __ftol, the angles 11ee50 / 11ed80, the
std::list code. Fixture boundaries, each a plain lookup in supplied data: the
creatures' virtual accessors (side, number alive, shots, abilities, effects,
footprint size). See decomp/threats.md.
"""
import argparse
import importlib.util
import random
from pathlib import Path

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

HEAP = 0x7000000
VB = 0xe00
FIELD = HEAP + 0x30000
RECORD, LIST = HEAP + 0x31000, HEAP + 0x31100
POINT = HEAP + 0x31800
CREATURES = HEAP + 0x40000  # 0x2000 bytes each
EFFECTS = [0x06, 0x0b, 0xba, 0x9a]
ABILITIES = [0x25, 0x1d, 0x33, 0x00]


def bits(mask, values):
    return [v for i, v in enumerate(values) if mask >> i & 1]


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.uc = self.o.uc
        self.uc.mem_map(HEAP, 0x80000)

    def creature(self, k, c):
        """c: side, alive, effects mask, abilities mask, shots, flag_9bc, size, x, y, facing."""
        o, obj, slot = self.o, CREATURES + 0x2000 * k, 8 * k
        self.uc.mem_write(obj, bytes(0x2000))
        table, vbtable, base_vt = obj + 0x1f00, obj + 0x1f80, obj + 0x1fc0
        alive_vt, vbtable2 = obj + 0x1e00, obj + 0x1e80
        o.word(obj + 0x98, table)
        o.word(table + 0x68, o.lookup(slot, bits(c['abilities'], ABILITIES)))
        o.word(table + 0x4c, o.accessor(slot + 1, c['shots'], pop=0))
        o.word(table + 0x74, o.accessor(slot + 2, c['side'], pop=0))
        o.word(obj + 0x9c, vbtable)
        o.word(vbtable + 8, VB)
        effects_vt = obj + 0x1d00
        o.word(obj + 0x9c + VB, effects_vt)
        o.word(effects_vt + 8, o.lookup(slot + 3, bits(c['effects'], EFFECTS)))
        # t_combat_object_base at +8: virtual +8 is the footprint size; +0xc the position.
        o.word(obj + 8, base_vt)
        o.word(base_vt + 8, o.accessor(slot + 4, c['size'], pop=0))
        o.word(obj + 0xc, c['x'])
        o.word(obj + 0x10, c['y'])
        o.word(obj + 0x6c, c['facing'])
        # +0x9b4: virtual +0x34 is "number > 0"; its +4 virtual base reaches the same effects.
        o.word(obj + 0x9b4, alive_vt)
        o.word(alive_vt + 0x34, o.accessor(slot + 5, c['alive'], pop=0))
        o.word(obj + 0x9b8, vbtable2)
        o.word(vbtable2 + 4, 0x9c + VB - 0x9b8)
        self.uc.mem_write(obj + 0x9bc, bytes((c['flag'],)))
        o.word(obj + 0xa18, FIELD)
        return obj

    def run(self, creatures, at):
        """creatures[0] is the shooter, standing on cell `at`; all are in the field's list."""
        o = self.o
        o.arena_next = reference.ARENA
        objects = [self.creature(k, c) for k, c in enumerate(creatures)]
        # The field's creature list (+0xd4): a std::list head and one node per creature.
        nodes = [LIST + 16 * (i + 1) for i in range(len(objects))]
        ring = [LIST] + nodes
        for i, node in enumerate(ring):
            o.word(node, ring[(i + 1) % len(ring)])
            o.word(node + 4, ring[i - 1])
        for node, obj in zip(nodes, objects):
            o.word(node + 8, obj)
        o.word(FIELD + 0xd4, LIST)
        # The record: a std::list of creatures (+4 head, +8 size).
        head = RECORD + 0x40
        o.word(head, head)
        o.word(head + 4, head)
        o.word(RECORD + 4, head)
        o.word(RECORD + 8, 0)
        o.word(POINT, at[0])
        o.word(POINT + 4, at[1])
        o.word(POINT + 8, 0)
        o.call(0x1f64c0, (RECORD, POINT), this=objects[0])
        count = o.read_word(RECORD + 8)
        members, node = [], o.read_word(head)
        while node != head:
            members.append(objects.index(o.read_word(node + 8)))
            node = o.read_word(node)
        if len(members) != count:
            raise RuntimeError('record count disagrees with its list')
        return count, sum(1 << m for m in members)


def scenario(rng):
    size = rng.choice([1, 2, 3, 3, 4, 5, 7])
    at = (rng.randrange(30, 70), rng.randrange(30, 70))
    shooter = dict(side=rng.randrange(2), alive=int(rng.random() < 0.9),
                   effects=rng.choice([0, 0, 0, 1, 2, 4]), abilities=4 if rng.random() < 0.85 else rng.choice([0, 1]),
                   shots=rng.choice([0, 1, 3, 5, 5]), flag=int(rng.random() < 0.08), size=size,
                   x=at[0] * 16 + rng.randrange(16), y=at[1] * 16 + rng.randrange(16), facing=rng.randrange(8))
    others = []
    for _ in range(rng.randrange(0, 8)):
        osize = rng.choice([1, 2, 3, 4, 5, 7])
        spread = rng.choice([2, 3, 5, 8, 14])
        others.append(dict(
            side=rng.randrange(2), alive=int(rng.random() < 0.85),
            effects=rng.choice([0, 0, 0, 0, 1, 2, 4, 8, 3]), abilities=rng.choice([0, 0, 0, 1, 2, 3, 4, 8]),
            shots=rng.choice([0, 2]), flag=int(rng.random() < 0.05), size=osize,
            x=(at[0] + rng.randrange(-spread, spread + 1)) * 16 + rng.choice([0, 0, rng.randrange(16)]),
            y=(at[1] + rng.randrange(-spread, spread + 1)) * 16 + rng.choice([0, 0, rng.randrange(16)]),
            facing=rng.randrange(8)))
    return at, [shooter] + others


FIELDS = ['side', 'alive', 'effects', 'abilities', 'shots', 'flag', 'size', 'x', 'y', 'facing']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=3000)
    parser.add_argument('--seed', type=int, default=210)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(args.seed)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# atx aty n {side alive effects abilities shots flag9bc size x y facing}*n -> count members',
             '# creature 0 is the shooter; positions in 16ths of a cell; effects bits 0x06 0x0b 0xba 0x9a;',
             '# abilities bits long_weapon hydra_strike ranged 3_headed; members: bit per creature index']
    totals = [0] * 8
    for _ in range(args.count):
        at, creatures = scenario(rng)
        count, members = bench.run(creatures, at)
        totals[min(count, 7)] += 1
        fields = [at[0], at[1], len(creatures)] + [c[f] for c in creatures for f in FIELDS] + [count, members]
        lines.append(' '.join(str(v) for v in fields))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe threat lists; by count: {}'.format(args.count, totals))


if __name__ == '__main__':
    main()
