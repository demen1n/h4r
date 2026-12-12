#!/usr/bin/env python3
"""Record each creature's abilities as the Buka 3.0 exe sets them.

The list is not in any game table: a static initializer (2545f0) builds 74 records, one per
creature type, each by a constructor that takes the type and one to four ability numbers
(254d00 one, 254dd0 two, 254fa0 three, 255180 four). After `table.creatures` is loaded,
255d60 copies each record's list into the creature's traits and sets the bits of the
ability set (+0xcc of the 0xe0-byte traits record at VA 0xab2858; numbers below 0x56).

The arguments are immediate pushes right before each call, so the initializer is read,
not executed: the script checks that every push is an immediate and that the number of
pushes matches the constructor called. Output: creature id, then the ability numbers in
the order given (hex), tab separated.

usage: .venv/bin/python -I tools/testbench/creature_abilities.py --exe bin/heroes4.exe \
           --out crates/h4-rules/tests/creature_abilities.tsv
"""
import argparse
import hashlib

import capstone
import pefile

SHA256 = '175eacb4838c86e5aee03f31e2406004a06dd238933517e2df40669cf17d36ff'
INITIALIZER, INITIALIZER_SIZE = 0x2545f0, 0x4c7
# Constructor RVA -> how many abilities it takes.
CONSTRUCTORS = {0x254d00: 1, 0x254dd0: 2, 0x254fa0: 3, 0x255180: 4}
CREATURES, ABILITIES = 74, 0x56


def read(exe):
    data = open(exe, 'rb').read()
    digest = hashlib.sha256(data).hexdigest()
    if digest != SHA256:
        raise SystemExit(f'unsupported exe SHA256: {digest}; expected rus-3.0 {SHA256}')
    pe = pefile.PE(data=data)
    base = pe.OPTIONAL_HEADER.ImageBase
    code = pe.get_data(INITIALIZER, INITIALIZER_SIZE)
    md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_32)
    records, pushes = {}, []
    for insn in md.disasm(code, base + INITIALIZER):
        if insn.mnemonic == 'push':
            pushes.append(int(insn.op_str, 0))  # fails loudly on a register push
        elif insn.mnemonic == 'call':
            target = int(insn.op_str, 0) - base
            if target not in CONSTRUCTORS:
                raise SystemExit(f'unexpected call at {insn.address - base:x}')
            # Arguments are pushed last to first: the creature type is pushed last.
            creature, *abilities = reversed(pushes)
            if len(abilities) != CONSTRUCTORS[target]:
                raise SystemExit(f'argument count at {insn.address - base:x}')
            if creature in records or not 0 <= creature < CREATURES:
                raise SystemExit(f'bad creature {creature} at {insn.address - base:x}')
            if any(not 0 <= a < ABILITIES for a in abilities):
                raise SystemExit(f'bad ability at {insn.address - base:x}')
            records[creature] = abilities
            pushes = []
        elif insn.mnemonic == 'mov' and insn.op_str.startswith('ecx, '):
            continue  # `this`: the record's static address
        elif insn.mnemonic in ('ret', 'jmp'):
            break
        else:
            raise SystemExit(f'unexpected {insn.mnemonic} {insn.op_str} at {insn.address - base:x}')
    if sorted(records) != list(range(CREATURES)):
        raise SystemExit(f'{len(records)} creatures, expected {CREATURES}')
    return records


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--exe', required=True)
    parser.add_argument('--out', required=True)
    args = parser.parse_args()
    records = read(args.exe)
    with open(args.out, 'w') as out:
        out.write('# creature id (enum order) and its abilities (t_creature_ability numbers, hex),\n')
        out.write('# as the static initializer 2545f0 gives them; tools/testbench/creature_abilities.py\n')
        for creature in range(CREATURES):
            out.write('\t'.join([str(creature)] + [f'{a:02x}' for a in records[creature]]) + '\n')
    print(f'{CREATURES} creatures, {sum(map(len, records.values()))} abilities')


if __name__ == '__main__':
    main()
