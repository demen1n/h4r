#!/usr/bin/env python3
"""Record Buka 3.0 reference vectors for the recolouring of units (frozen, stoned).

Executes, whole, the arithmetic of 1951e0 on one colour: 348460 (RGB to hue, saturation,
value), 3480e0 (hue), 3480a0 (brightness), 348160 (saturation) and 3482f0 (back to a 24-bit
colour), in that order. Nothing stands in for the rules.

Colours that end up without any saturation are left out: 3482f0 packs those as a 16-bit
pixel, for which the screen format would be needed.
"""
import argparse
import importlib.util
import random
from pathlib import Path

spec = importlib.util.spec_from_file_location('reference', Path(__file__).with_name('compare.py'))
reference = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reference)

HEAP = 0x7000000
PIXEL, OUT = HEAP, HEAP + 0x100


class Bench:
    def __init__(self, exe):
        self.o = reference.Original(exe)
        self.o.uc.mem_map(HEAP, 0x1000)

    def recolor(self, rgb, hue, saturation, brightness):
        """The new colour, or None if it has no saturation."""
        call = self.o.call
        call(0x348460, rgb, this=PIXEL)
        # Strength 0 leaves the hue alone, 256 replaces it.
        call(0x3480e0, (hue or 0, 0 if hue is None else 0x100), this=PIXEL)
        call(0x3480a0, (brightness,), this=PIXEL)
        call(0x348160, (saturation,), this=PIXEL)
        if self.o.uc.mem_read(PIXEL + 3, 1)[0] == 0:
            return None
        call(0x3482f0, (OUT,), this=PIXEL)
        b, g, r = self.o.uc.mem_read(OUT, 3)
        return r, g, b


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--count', type=int, default=2000)
    args = parser.parse_args()
    bench = Bench(args.exe)
    rng = random.Random(267)
    lines = ['# Buka 3.0 SHA-256 ' + reference.SHA256,
             '# r g b hue(- = its own) saturation brightness -> r g b']
    while len(lines) < args.count + 2:
        rgb = tuple(rng.choice((0, 255, rng.randrange(256), rng.randrange(256))) for _ in range(3))
        hue, saturation, brightness = rng.choice((
            (430, 400, 500), (None, 256, 256), (None, rng.randrange(256), 256),
            (rng.randrange(768), rng.randrange(1, 600), rng.randrange(1, 600))))
        new = bench.recolor(rgb, hue, saturation, brightness)
        if new is not None:
            lines.append('{} {} {} {} {} {} -> {} {} {}'.format(
                *rgb, '-' if hue is None else hue, saturation, brightness, *new))
    args.out.write_text('\n'.join(lines) + '\n')
    print('{} original-exe colours'.format(args.count))


if __name__ == '__main__':
    main()
