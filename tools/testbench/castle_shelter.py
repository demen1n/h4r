#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for who is caught by what falls on a point in a siege.

Executes 176870 whole on a field with a castle: the front wall (+0x5c, its first row) shelters
whoever stands behind it, unless the point is behind it too. Without a castle (level 0) the row
means nothing. With the distance to the edge 1f40f0; area_shot.py has the same function in the
open field. Nobody here is dead or has an effect.
"""
import argparse
import importlib.util
import random
from pathlib import Path

spec = importlib.util.spec_from_file_location('siege_field', Path(__file__).with_name('siege_field.py'))
siege = importlib.util.module_from_spec(spec)
spec.loader.exec_module(siege)


def caught(bench, level, wall, radius, point, units):
    o = bench.o
    bench.new_field(level)
    o.word(bench.field + 0x5c, wall)
    people = [bench.creature(at, size) for at, size in units]
    nodes = [bench.list_head() for _ in range(len(people) + 1)]
    for i, node in enumerate(nodes):
        o.word(node, nodes[(i + 1) % len(nodes)])
        o.word(node + 4, nodes[i - 1])
        if i:
            o.word(node + 8, people[i - 1])
    o.word(bench.field + 0xd4, nodes[0])
    out = bench.alloc(16)
    bench.call(0x176870, (out, bench.point(*point, 0), radius, 0), this=bench.field)
    result, head = [], o.read_word(out + 4)
    node = o.read_word(head)
    while node != head:
        result.append(people.index(o.read_word(node + 8)))
        node = o.read_word(node)
    return result


def scenario(rng):
    wall = rng.randint(44, 52)
    units = []
    for column in range(38, 66, 9):
        size = rng.randint(2, 7)
        units.append(((wall + rng.randint(-size - 3, 4), column + rng.randint(0, 1)), size))
    # Near the wall, on both sides of it.
    point = 16 * (wall + rng.randint(-4, 4)) + rng.randint(0, 15), 16 * rng.randint(40, 62) + rng.randint(0, 15)
    return rng.choice([0, 1, 2, 3, 3]), wall, rng.choice([32, 64, 96, 160, 320]), point, units


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=400)
    args = parser.parse_args()
    bench, rng = siege.SiegeBench(args.exe), random.Random(176)
    lines = ['# Buka 3.0 SHA-256 ' + siege.reference.SHA256,
             '# tools/testbench/castle_shelter.py',
             '# level, first row of the wall, radius, point (1/16 of a cell) | units x,y,size -> who is caught']
    sheltered = 0
    for _ in range(args.count):
        level, wall, radius, point, units = scenario(rng)
        who = caught(bench, level, wall, radius, point, units)
        sheltered += who != caught(bench, 0, wall, radius, point, units)
        lines.append('{} {} {} {},{} | {} -> {}'.format(
            level, wall, radius, *point, ' '.join('{},{},{}'.format(*at, s) for at, s in units),
            ' '.join(map(str, who)) or '-'))
    args.out.write_text('\n'.join(lines) + '\n')
    print(args.count, 'points, the wall shelters somebody in', sheltered)


if __name__ == '__main__':
    main()
