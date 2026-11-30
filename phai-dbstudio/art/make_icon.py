"""Phai Database Studio's icon, version C: a white drum, the table overlapping its lower right,
a bamboo sprig (a stem with a node, three leaves) coming out of its side; a red tile.
Drawn at 8x and scaled down; 16-40 px drawn simpler (no rings, no midribs, two big leaves,
bigger table cells) so they stay sharp. Writes phai-dbstudio.ico (PNG entries, 15 sizes) and
a preview sheet."""
import io
import math
import struct
import sys

from PIL import Image, ImageDraw, ImageFilter

RED = (220, 53, 69, 255)
WHITE = (255, 255, 255, 255)
RING = (240, 185, 192, 255)
TABLE = (143, 29, 43, 255)
LEAF1 = (155, 214, 90, 255)
LEAF2 = (139, 203, 76, 255)
LEAF3 = (116, 187, 60, 255)
RIB = (95, 158, 47, 255)
STEM = (74, 132, 36, 255)
NODE = (47, 94, 23, 255)

SS = 8  # supersampling


def bez(p0, p1, p2, p3, n=24):
    return [tuple((1 - t) ** 3 * a + 3 * (1 - t) ** 2 * t * b + 3 * (1 - t) * t * t * c + t ** 3 * d for a, b, c, d in zip(p0, p1, p2, p3)) for t in (i / n for i in range(n + 1))]


# The leaf in its own units, pointing right from (0, 0): as the SVG drew it.
LEAF = bez((0, 0), (10, -7), (34, -9), (48, -1)) + bez((48, -1), (34, 4), (10, 5), (0, 0))[1:]
RIBLINE = bez((3, 0), (16, -2), (32, -3), (45, -1))


def place(points, tx, ty, deg, s):
    a = math.radians(deg)
    ca, sa = math.cos(a), math.sin(a)
    return [(tx + s * (x * ca - y * sa), ty + s * (x * sa + y * ca)) for x, y in points]


def draw_icon(size, simple):
    k = size * SS / 130.0
    im = Image.new("RGBA", (size * SS, size * SS), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    P = lambda pts: [(x * k, y * k) for x, y in pts]
    # The tile.
    d.rounded_rectangle([0, 0, 130 * k - 1, 130 * k - 1], radius=28 * k, fill=RED)

    def line(a, b, w, col):
        d.line(P([a, b]), fill=col, width=max(1, round(w * k)))
        for x, y in (a, b):
            r = w * k / 2
            d.ellipse([x * k - r, y * k - r, x * k + r, y * k + r], fill=col)

    def leaf(tx, ty, deg, s, col, rib, fat=1.0):
        d.polygon(P(place([(x, y * fat) for x, y in LEAF], tx, ty, deg, s)), fill=col)
        if rib and not simple:
            d.line(P(place(RIBLINE, tx, ty, deg, s)), fill=RIB, width=max(1, round(0.9 * k)))

    if simple:
        # Two big leaves on a thick stem: what still reads at 16-40 px.
        line((72, 46), (90, 26), 6, STEM)
        leaf(90, 26, -28, 0.7, (168, 224, 99, 255), False, 2.0)
        leaf(84, 32, 22, 0.62, LEAF1, False, 2.0)
    else:
        line((74, 44), (92, 24), 3, STEM)
        line((82, 35), (87, 30), 3.8, NODE)
        leaf(92, 24, -15, 0.5, LEAF1, True)
        leaf(92, 24, -78, 0.4, LEAF2, True)
        leaf(84, 33, 22, 0.45, LEAF3, True)
    # The drum: its body, its bottom, its top.
    cx, rx, ry, top, bottom = 52, 28, 9, 36, 86
    d.rectangle(P([(cx - rx, top), (cx + rx, bottom)]), fill=WHITE)
    d.ellipse(P([(cx - rx, bottom - ry), (cx + rx, bottom + ry)]), fill=WHITE)
    d.ellipse(P([(cx - rx, top - ry), (cx + rx, top + ry)]), fill=WHITE, outline=RING, width=max(1, round(1.5 * k)))
    if not simple:
        for y in (53, 70):
            d.arc(P([(cx - rx, y - ry), (cx + rx, y + ry)]), 0, 180, fill=RING, width=max(1, round(2.2 * k)))
    # The table, overlapping the drum's lower right.
    tx, ty, tw, th = 66, 60, 46, 36
    d.rounded_rectangle(P([(tx, ty), (tx + tw, ty + th)]), radius=5 * k, fill=TABLE)
    if simple:
        # Two by two, bigger cells.
        for (x, y) in ((tx + 5, ty + 12), (tx + 24, ty + 12), (tx + 5, ty + 24), (tx + 24, ty + 24)):
            d.rectangle(P([(x, y), (x + 17, y + 9)]), fill=WHITE)
    else:
        for (x, y) in ((70, 72), (90, 72), (70, 83), (90, 83)):
            d.rectangle(P([(x, y), (x + 18, y + 9)]), fill=WHITE)
    out = im.resize((size, size), Image.LANCZOS)
    if size <= 48:
        out = out.filter(ImageFilter.UnsharpMask(radius=0.6, percent=60, threshold=0))
    return out


SIZES = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256]


def main(ico_path, sheet_path):
    images = [draw_icon(s, s <= 40) for s in SIZES]
    blobs = []
    for im in images:
        b = io.BytesIO()
        im.save(b, "PNG", optimize=True)
        blobs.append(b.getvalue())
    head = struct.pack("<HHH", 0, 1, len(images))
    offset = 6 + 16 * len(images)
    entries = b""
    for s, blob in zip(SIZES, blobs):
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
    open(ico_path, "wb").write(head + entries + b"".join(blobs))
    # A sheet: each size on white and on a dark taskbar colour.
    w = sum(SIZES) + 10 * (len(SIZES) + 1)
    sheet = Image.new("RGBA", (w, 2 * 256 + 30), (255, 255, 255, 255))
    ImageDraw.Draw(sheet).rectangle([0, 256 + 20, w, 2 * 256 + 30], fill=(32, 32, 32, 255))
    x = 10
    for s, im in zip(SIZES, images):
        sheet.alpha_composite(im, (x, 256 - s))
        sheet.alpha_composite(im, (x, 2 * 256 + 20 - s))
        x += s + 10
    sheet.save(sheet_path)
    print("ok", len(images), offset, "bytes")


main(sys.argv[1], sys.argv[2])
