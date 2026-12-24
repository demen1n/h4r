#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for measuring text and breaking it into lines.

Executes whole: the width of a line (31bb60) and breaking a text into lines
(31be80), with the exe's own std::string and std::vector code.
Fixture inputs: fonts made up here (glyph widths and the spaces around them; no
pictures, no game data), texts and line widths.
"""
import argparse
import importlib.util
import random
from pathlib import Path

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

FONT, LINES, TEXT, GLYPHS = 0x7000000, 0x7000100, 0x7000200, 0x7002000
GLYPH_SIZE = 0x2c


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(FONT, 0x10000)

    def set_font(self, first, glyphs):
        o = self.o
        o.word(FONT + 8, first)
        o.word(FONT + 0xc, 10)
        o.word(FONT + 0x14, len(glyphs))
        o.word(FONT + 0x18, GLYPHS)
        for i, (width, before, after) in enumerate(glyphs):
            at = GLYPHS + i * GLYPH_SIZE
            for offset, value in ((4, width), (8, 10), (0x14, before), (0x18, after)):
                o.word(at + offset, value)

    def signed(self, result):
        value = int(result)
        return value - 2**32 if value >= 2**31 else value

    def width(self, text):
        self.o.uc.mem_write(TEXT, text + b'\0')
        return self.signed(self.o.call(0x31bb60, (TEXT,), this=FONT))

    def wrap(self, text, width):
        o = self.o
        o.arena_next = reference.ARENA
        o.uc.mem_write(TEXT, text + b'\0')
        o.uc.mem_write(LINES, bytes(16))
        widest = self.signed(o.call(0x31be80, (LINES, TEXT, width), this=FONT))
        begin, end = o.read_word(LINES + 4), o.read_word(LINES + 8)
        lines = []
        for at in range(begin, end, 16):
            data, length = o.read_word(at + 4), o.read_word(at + 8)
            lines.append(bytes(o.uc.mem_read(data, length)) if length else b'')
        return widest, lines


def fonts(rng):
    """(first code, [(width, before, after)]): plain, like the game's, and cramped ones."""
    yield 32, [(4, 0, 0)] * 224
    yield 32, [(rng.randint(2, 8), 0, 0) for _ in range(224)]
    for _ in range(3):
        yield 30, [(rng.randint(1, 16), rng.randint(0, 2), rng.randint(-1, 4)) for _ in range(226)]
    yield 30, [(rng.randint(8, 25), rng.randint(0, 3), rng.randint(-7, 4)) for _ in range(226)]
    yield 97, [(rng.randint(1, 9), rng.randint(-2, 2), rng.randint(-2, 2)) for _ in range(20)]


def texts(rng):
    letters = b'abcdefgABC.,!?-0123' + bytes(range(0xc0, 0x100))
    for _ in range(40):
        words = [bytes(rng.choice(letters) for _ in range(rng.randint(1, 12))) for _ in range(rng.randint(1, 9))]
        text = b''
        for word in words:
            text += word + rng.choice([b' '] * 8 + [b'  ', b'   ', b'\n', b'\n\n', b' \n', b'\n '])
        yield text if rng.random() < 0.3 else text.rstrip()
    yield from (b' ', b'   a', b'\n', b'a\n', b' \n b', b'a' * 60)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    bench, rng = Bench(args.exe), random.Random(109)
    out = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
           '# F first-code width,before,after ... (a font for the lines below)',
           '# W text -> width (31bb60)',
           '# L max-width text -> widest lines... (31be80); texts are hex, "-" is an empty one']
    cases = 0

    def coded(text):
        return text.hex() or '-'

    for first, glyphs in fonts(rng):
        bench.set_font(first, glyphs)
        out.append('F {} {}'.format(first, ' '.join('{},{},{}'.format(*g) for g in glyphs)))
        for text in texts(rng):
            line = text.replace(b'\n', b'')
            out.append('W {} {}'.format(coded(line), bench.width(line)))
            for width in (rng.randint(1, 30), rng.randint(30, 120), rng.randint(120, 400)):
                widest, lines = bench.wrap(text, width)
                out.append(' '.join(['L', str(width), coded(text), str(widest)] + [coded(x) for x in lines]))
                cases += 1
    args.out.write_text('\n'.join(out) + '\n')
    print('{} texts broken into lines -> {}'.format(cases, args.out))


if __name__ == '__main__':
    main()
