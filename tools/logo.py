#!/usr/bin/env python3
"""logo.py: makes the program's icon and the logo of the setup out of crates/reduckburg/assets/icon.svg and logo.svg. Needs rsvg-convert and Pillow.

The setup's file is as simple as can be, so that nothing has to be added for reading it: width and height as two bytes each, low one first, then
runs of equal pixels: how many (1 to 255), red, green, blue, alpha."""
import os, struct, subprocess, tempfile
from PIL import Image

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'crates')
ASSETS = os.path.join(ROOT, 'reduckburg', 'assets')
LOGO_WIDTH = 1000


def drawn(svg, width, to):
    subprocess.run(['rsvg-convert', '-w', str(width), os.path.join(ASSETS, svg), '-o', to], check=True)
    return Image.open(to).convert('RGBA')


def runs(im):
    pixels = list(im.getdata())
    out, i = bytearray(struct.pack('<HH', *im.size)), 0
    while i < len(pixels):
        n = 1
        while n < 255 and i + n < len(pixels) and pixels[i + n] == pixels[i]:
            n += 1
        out += bytes((n, *pixels[i]))
        i += n
    return bytes(out)


if os.path.exists(os.path.join(ASSETS, 'icon.svg')):
    drawn('icon.svg', 256, os.path.join(ASSETS, 'reduckburg.png')).save(os.path.join(ASSETS, 'reduckburg.png'), optimize=True)
# For the Windows program, with a picture of its own in each size: a count, then 16 bytes for each, then the pictures.
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
with tempfile.TemporaryDirectory() as folder:
    pictures = []
    for n in SIZES:
        name = os.path.join(folder, f'{n}.png')
        drawn('icon.svg', n, name).save(name, optimize=True)
        pictures.append(open(name, 'rb').read())
at, head = 6 + 16 * len(SIZES), struct.pack('<HHH', 0, 1, len(SIZES))
for n, picture in zip(SIZES, pictures):
    head += struct.pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(picture), at)
    at += len(picture)
with open(os.path.join(ASSETS, 'reduckburg.ico'), 'wb') as f:
    f.write(head + b''.join(pictures))

with tempfile.TemporaryDirectory() as folder:
    logo = drawn('logo.svg', LOGO_WIDTH, os.path.join(folder, 'logo.png'))
if not os.path.isdir(os.path.join(ROOT, 'duck-setup', 'assets')):
    raise SystemExit('the setup shows no logo here')
data = runs(logo)
with open(os.path.join(ROOT, 'duck-setup', 'assets', 'logo.runs'), 'wb') as f:
    f.write(data)
print(logo.size, len(data), 'bytes')
