#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for who a spreading melee blow hits.

Executes the list builders of the strike 16e520: 16cc40 (arc breath, radius reach + 9,
friends too), 16cf50 (hydra and three heads: enemies within reach + 2) and 16d4c0 (breath:
the line through the target), with their calls: the reach 1ef5e0, the arc 1efcd0, the angle
11ee50, the cached arc mask 48b350, the footprint center f100, the row table, the cells'
get_creature / get_attackable_object, the x87 distance and __ftol, the std::list code.
Fixture boundaries, plain lookups in supplied data: the creatures' virtual accessors,
"is friendly" (ccf0, compared by side) and the dynamic cast of a cell's object to a
creature (everything here is one). See decomp/area_strike.md.

usage: .venv/bin/python tools/testbench/area_strike.py --exe bin/heroes4.exe \
           --out crates/h4-rules/tests/area_strike_vectors.tsv
"""
import argparse
import importlib.util
import random
import struct
from pathlib import Path

from unicorn.x86_const import UC_X86_REG_EAX, UC_X86_REG_ECX, UC_X86_REG_EIP, UC_X86_REG_ESP

spec = importlib.util.spec_from_file_location('zones', Path(__file__).with_name('zone_of_control.py'))
zones = importlib.util.module_from_spec(spec)
spec.loader.exec_module(zones)
reference = zones.reference

BASE, HEAP, VB = zones.BASE, zones.HEAP, zones.VB
NODES = HEAP + 0xc0000
MAX_CREATURES = zones.MAX_CREATURES
THREE_HEADED, BREATH, FIRE_RESISTANCE, HYDRA, LONG_WEAPON, ARC_BREATH = 0x00, 0x09, 0x15, 0x1d, 0x25, 0x54
SANCTUARY = 0x89
KINDS = {'breath': BREATH, 'arc': ARC_BREATH, 'hydra': HYDRA, 'three': THREE_HEADED}


class Original(reference.Original):
    """The common services, plus the dynamic cast: every object here is a creature."""

    def service(self, uc, address, size, user_data):
        if address != BASE + 0x4ed444:
            return super().service(uc, address, size, user_data)
        sp = uc.reg_read(UC_X86_REG_ESP)
        uc.reg_write(UC_X86_REG_EAX, self.read_word(sp + 4))
        uc.reg_write(UC_X86_REG_EIP, self.read_word(sp))
        uc.reg_write(UC_X86_REG_ESP, sp + 4)


reference.Original = Original  # what the base bench creates


class Bench(zones.Bench):
    def __init__(self, exe):
        super().__init__(exe)
        self.boundary(BASE + 0xccf0, self.friendly, 4)
        # The cells of the round footprints, as the game's own constructor makes them.
        self.masks = {}
        for size in range(1, 8):
            at = zones.FOOTPRINTS + 0x100 * size
            self.o.call(0x1fc340, (size,), this=at)
            cells = self.uc.mem_read(self.o.read_word(at + 8), size * size)
            self.masks[size] = {(i, j) for i in range(size) for j in range(size) if cells[i * size + j]}

    def boundary(self, address, handler, pop):
        def run(uc, at, size, _):
            sp = uc.reg_read(UC_X86_REG_ESP)
            uc.reg_write(UC_X86_REG_EAX, handler(uc, sp))
            uc.reg_write(UC_X86_REG_EIP, self.o.read_word(sp))
            uc.reg_write(UC_X86_REG_ESP, sp + 4 + pop)
        self.uc.hook_add(zones.UC_HOOK_CODE, run, begin=address, end=address)

    def friendly(self, uc, sp):
        me = (uc.reg_read(UC_X86_REG_ECX) - 0x98 - zones.CREATURES) // 0x1000
        other = (self.o.read_word(sp + 4) - 0x9c - VB - zones.CREATURES) // 0x1000
        return int(self.sides[me] == self.sides[other])

    def creature(self, index, c):
        o = self.o
        base = zones.CREATURES + 0x1000 * index
        code = zones.CODE + 0x400 * index
        self.uc.mem_write(base, bytes(0x1000))
        o.word(base + 4, 1000)
        own, stats, vbtable, base_vt, effects_vt = (base + x for x in (0xe00, 0xf00, 0xf80, 0xfc0, 0xe80))
        target, vbtable2 = base + 0xd80, base + 0xf90
        o.word(base, own)
        o.word(own + 0x24, self.stub_value(code + 0x2b0, base + 0x9b4))
        o.word(base + 0x98, stats)
        abilities = self.stub_lookup(code, c['abilities'])
        o.word(stats + 0x68, abilities)
        o.word(stats + 0x40, self.stub_value(code + 0x150, 5 * c['alive']))
        o.word(base + 0x9c, vbtable)
        o.word(vbtable + 8, VB)
        o.word(base + 0x9c + VB, effects_vt)
        o.word(effects_vt + 8, self.stub_lookup(code + 0x160, [SANCTUARY] if c['sanctuary'] else []))
        o.word(base + 8, base_vt)
        o.word(base_vt + 4, self.stub_value(code + 0x2c0, c['alive']))
        o.word(base_vt + 8, self.stub_value(code + 0x2a0, c['size']))
        self.uc.mem_write(base + 0xc, struct.pack('<iii', c['x'] * 16, c['y'] * 16, 0))
        # What blows and shots hit: the object at +0x9b4.
        o.word(base + 0x9b4, target)
        o.word(target + 0x20, self.stub_value(code + 0x2d0, base))
        o.word(target + 0x30, abilities)
        o.word(target + 0x34, self.stub_value(code + 0x2e0, c['alive']))
        o.word(base + 0x9b8, vbtable2)
        o.word(vbtable2 + 4, 0x9c + VB - 0x9b8)
        return base

    def occupy(self, world):
        """Put every creature on the object lists of its cells (cell +8)."""
        o, node = self.o, NODES
        for x, (start, end) in enumerate(world['rows']):
            for y in range(start, end):
                head, node = node, node + 16
                members = [i for i, c in enumerate(world['creatures'])
                           if (x - c['x'], y - c['y']) in self.masks[c['size']]]
                ring = [head] + [node + 16 * k for k in range(len(members))]
                node += 16 * len(members)
                for k, at in enumerate(ring):
                    o.word(at, ring[(k + 1) % len(ring)])
                    o.word(at + 4, ring[k - 1])
                for at, i in zip(ring[1:], members):
                    o.word(at + 8, self.objects[i])
                o.word(self.cell(x, y) + 8, head)
        if node >= HEAP + 0x100000:
            raise RuntimeError('the fixture heap is too small')

    def members(self, out, offset):
        o = self.o
        head = o.read_word(out + 4)
        node, found = o.read_word(head), []
        while node != head:
            found.append(self.objects.index(o.read_word(node + 8) - offset))
            node = o.read_word(node)
        if len(found) != o.read_word(out + 8):
            raise RuntimeError('list size disagrees')
        return found

    def run(self, world):
        o = self.o
        self.sides = [c['side'] for c in world['creatures']]
        self.build(world)
        self.occupy(world)
        me, victim = world['creatures'][:2]
        a, t = self.objects[0], self.objects[1] + 0x9b4
        out, pa, pt = zones.OUT, zones.POINT, zones.POINT + 0x40
        if world['kind'] == 'breath':
            self.uc.mem_write(pa, struct.pack('<ii', me['x'], me['y']))
            self.uc.mem_write(pt, struct.pack('<ii', victim['x'], victim['y']))
            o.call(0x16d4c0, (out, a, t, pa, pt, 0), this=zones.FIELD)
            # 16da90 then skips the fire-resistant.
            return [i for i in self.members(out, 0) if FIRE_RESISTANCE not in world['creatures'][i]['abilities']]
        center = lambda c: struct.pack('<iii', c['x'] * 16 + c['size'] * 8, c['y'] * 16 + c['size'] * 8, 0)
        self.uc.mem_write(pa, center(me))
        self.uc.mem_write(pt, center(victim))
        angle = int(o.call(0x11ee50, (pa, pt), callee_pop=False))
        self.uc.mem_write(pa, struct.pack('<Iii', angle, me['x'], me['y']))
        if world['kind'] == 'arc':
            reach = int(o.call(0x1ef5e0, (), this=a)) & 0xff
            o.call(0x16cc40, (out, a, t, pa, reach + 9, 1, 0), this=zones.FIELD)
        else:
            o.call(0x16cf50, (out, a, t, pa, 0, 1), this=zones.FIELD)
        found = self.members(out, 0x9b4)
        if found[0] != 1:
            raise RuntimeError('the target is not first')
        return found[1:]


def scenario(rng, masks):
    height = rng.randint(18, 40)
    rows = []
    for x in range(height):
        inset = abs(x - height // 2) // 2
        rows.append((inset, height - inset))
    kind = rng.choice(list(KINDS))
    creatures = []
    taken = set()

    def place(near, spread, **fixed):
        size = rng.choice([1, 2, 3, 3, 4, 5, 6, 7])
        for _ in range(60):
            x, y = (n + rng.randint(-spread, spread) for n in near)
            cells = {(x + i, y + j) for i, j in masks[size]}
            if cells & taken or any(not (0 <= i < height and rows[i][0] <= j < rows[i][1]) for i, j in cells):
                continue
            taken.update(cells)
            abilities = [FIRE_RESISTANCE] if rng.random() < 0.15 else []
            c = dict(x=x, y=y, size=size, side=rng.randrange(2), alive=int(rng.random() < 0.9),
                     sanctuary=int(rng.random() < 0.08), abilities=abilities)
            c.update(fixed)
            creatures.append(c)
            return c
        return None

    own = [KINDS[kind]] + ([LONG_WEAPON] if rng.random() < 0.3 else [])
    middle = (height // 2 - 2, height // 2 - 2)
    me = place(middle, 6, side=0, alive=1, sanctuary=0, abilities=own)
    victim = me and place((me['x'], me['y']), 9, side=1, alive=1, sanctuary=0)
    if not victim:
        return scenario(rng, masks)
    for _ in range(rng.randint(1, MAX_CREATURES - 2)):
        near = rng.choice([me, victim, victim])
        place((near['x'], near['y']), 9)
    return dict(rows=rows, kind=kind, creatures=creatures)


def encode(world):
    rows = ';'.join('{}:{}'.format(*r) for r in world['rows'])
    creatures = ';'.join('{x}:{y}:{size}:{side}:{alive}:{sanctuary}:'.format(**c)
                         + ','.join('{:x}'.format(a) for a in c['abilities']) for c in world['creatures'])
    return '{} {} {}'.format(world['kind'], rows, creatures)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=400)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(220)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# kind rows creatures -> who else is hit, in order',
             '# rows: start:end per row; creatures: x:y:size:side:alive:sanctuary:abilities (hex);',
             '# creature 0 strikes creature 1']
    totals = {}
    for _ in range(args.count):
        world = scenario(rng, bench.masks)
        hit = bench.run(world)
        totals.setdefault(world['kind'], []).append(len(hit))
        lines.append('{} -> {}'.format(encode(world), ','.join(map(str, hit)) or '-'))
    args.out.write_text('\n'.join(lines) + '\n')
    for kind, counts in sorted(totals.items()):
        print('{}: {} blows, {} hit others, {} others in all'.format(
            kind, len(counts), sum(c > 0 for c in counts), sum(counts)))


if __name__ == '__main__':
    main()
