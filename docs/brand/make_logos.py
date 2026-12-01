"""The logos of phai-sql and Phai Database Studio, drawn once and written as SVG (for the web and
documents), PNG and, for the program, a Windows .ico.

The idea: phai (ไผ่) is bamboo; the colour is red - hot, small, fast (the owner's word,
2026-11-29). The leaf stays green: it is the bamboo's. A database is drawn as a cylinder; here the cylinder is a length
of bamboo - its joints across it - with a leaf growing from the top. phai-sql is the bamboo
cylinder itself; Phai Database Studio puts it, white, on a green tile with a small table beside it
(the studio where tables are designed), which is also the program's icon.

Run: python docs/brand/make_logos.py   (needs Pillow; writes into docs/brand and
     Phai Database Studio's repository beside this one, ../phai-database-studio)
"""
import math
import os

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

RED = "#d42a3c"
RED_DARK = "#8f1626"
RED_LIGHT = "#f06a78"
LEAF = "#6cc24a"
LEAF_DARK = "#4a9a30"
INK = "#1b2a24"
WHITE = "#ffffff"
TINT = "#fcebed"


def leaf_points(x, y, length, angle, width, n=24):
    """A leaf from (x, y) along `angle` (degrees, 0 = right, up is negative), as a polygon."""
    a = math.radians(angle)
    ux, uy = math.cos(a), math.sin(a)
    px, py = -uy, ux
    pts = []
    for i in range(n + 1):
        t = i / n
        w = width * math.sin(math.pi * t) * (1 - 0.35 * t)
        pts.append((x + ux * length * t + px * w, y + uy * length * t + py * w))
    for i in range(n, -1, -1):
        t = i / n
        w = width * math.sin(math.pi * t) * (1 - 0.35 * t)
        pts.append((x + ux * length * t - px * w * 0.55, y + uy * length * t - py * w * 0.55))
    return pts


def cylinder_parts(cx, top, bottom, rx, ry):
    """The parts of a bamboo cylinder: (kind, data) in drawing order."""
    parts = []
    parts.append(("body", (cx - rx, top, cx + rx, bottom)))
    parts.append(("bottom", (cx - rx, bottom - ry, cx + rx, bottom + ry)))
    # Two joints, as bamboo has between its lengths.
    n = 2
    for k in range(1, n + 1):
        y = top + (bottom - top) * k / (n + 1)
        parts.append(("joint", (cx - rx, y - ry, cx + rx, y + ry)))
    parts.append(("top", (cx - rx, top - ry, cx + rx, top + ry)))
    return parts


# ----------------------------------------------------------------------------- SVG

def svg_cylinder(cx, top, bottom, rx, ry, body, side, top_fill, joint, highlight=True):
    out = []
    out.append(f'<path d="M{cx - rx},{top} L{cx - rx},{bottom} A{rx},{ry} 0 0 0 {cx + rx},{bottom} L{cx + rx},{top} Z" fill="{body}"/>')
    if highlight:
        out.append(f'<path d="M{cx - rx * 0.72},{top + ry * 0.9} L{cx - rx * 0.72},{bottom + ry * 0.55}" stroke="{side}" stroke-width="{rx * 0.16:.1f}" stroke-linecap="round" opacity="0.55"/>')
    n = 2
    for k in range(1, n + 1):
        y = top + (bottom - top) * k / (n + 1)
        out.append(f'<path d="M{cx - rx},{y} A{rx},{ry} 0 0 0 {cx + rx},{y}" fill="none" stroke="{joint}" stroke-width="{ry * 0.42:.1f}"/>')
    out.append(f'<ellipse cx="{cx}" cy="{top}" rx="{rx}" ry="{ry}" fill="{top_fill}"/>')
    return "\n  ".join(out)


def svg_leaf(x, y, length, angle, width, fill, vein):
    pts = leaf_points(x, y, length, angle, width)
    d = "M" + " L".join(f"{a:.1f},{b:.1f}" for a, b in pts) + " Z"
    a = math.radians(angle)
    ex, ey = x + math.cos(a) * length * 0.8, y + math.sin(a) * length * 0.8
    return f'<path d="{d}" fill="{fill}"/>\n  <path d="M{x:.1f},{y:.1f} L{ex:.1f},{ey:.1f}" stroke="{vein}" stroke-width="{width * 0.12:.1f}" stroke-linecap="round" opacity="0.7"/>'


def sql_mark_svg(size=128):
    cyl = svg_cylinder(60, 44, 104, 36, 11, RED, RED_LIGHT, "#f7b3bb", RED_DARK)
    stem = f'<path d="M60,44 C60,36 64,28 72,22" stroke="{RED_DARK}" stroke-width="3" fill="none" stroke-linecap="round"/>'
    leaf1 = svg_leaf(70, 24, 40, -38, 11, LEAF, LEAF_DARK)
    leaf2 = svg_leaf(66, 30, 26, -150, 7, LEAF_DARK, RED_DARK)
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128" width="{size}" height="{size}">
  <title>phai-sql</title>
  {cyl}
  {stem}
  {leaf2}
  {leaf1}
</svg>
'''


def sql_logo_svg():
    mark = sql_mark_svg().split("\n", 2)[2].rsplit("</svg>", 1)[0]
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 680 128" width="680" height="128">
  <title>phai-sql</title>
  {mark}
  <text x="136" y="86" font-family="Segoe UI, Leelawadee UI, sans-serif" font-size="64" font-weight="600" fill="{INK}">phai<tspan fill="{RED}">-sql</tspan></text>
  <text x="139" y="114" font-family="Segoe UI, Leelawadee UI, sans-serif" font-size="17" fill="#5f6f68">Written in Rust: small, light on memory, fast. SQLite files, SQLCipher encryption</text>
</svg>
'''


def studio_icon_svg(size=256):
    tile = f'<rect x="8" y="8" width="240" height="240" rx="52" fill="{RED}"/>\n  <rect x="8" y="8" width="240" height="120" rx="52" fill="#ffffff" opacity="0.06"/>'
    cyl = svg_cylinder(112, 92, 190, 60, 18, WHITE, TINT, WHITE, "#f3c4ca", highlight=False)
    joints_fix = ""
    stem = f'<path d="M112,92 C112,78 118,66 130,58" stroke="#fde3e6" stroke-width="5" fill="none" stroke-linecap="round"/>'
    leaf1 = svg_leaf(128, 60, 66, -38, 18, "#b9f08f", "#7cc24a")
    leaf2 = svg_leaf(122, 70, 42, -152, 11, "#8fd96a", "#5aa83a")
    # The table at the corner: the studio where tables are designed.
    gx, gy, gw, gh = 156, 150, 76, 60
    grid = [f'<rect x="{gx}" y="{gy}" width="{gw}" height="{gh}" rx="9" fill="#ffffff" stroke="{RED_DARK}" stroke-width="5"/>',
            f'<rect x="{gx}" y="{gy}" width="{gw}" height="18" rx="9" fill="{RED_DARK}"/>',
            f'<rect x="{gx}" y="{gy + 9}" width="{gw}" height="9" fill="{RED_DARK}"/>',
            f'<path d="M{gx + gw / 2},{gy + 18} L{gx + gw / 2},{gy + gh}" stroke="{RED_DARK}" stroke-width="4"/>',
            f'<path d="M{gx},{gy + 39} L{gx + gw},{gy + 39}" stroke="{RED_DARK}" stroke-width="4"/>']
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="{size}" height="{size}">
  <title>Phai Database Studio</title>
  {tile}
  {cyl}
  {joints_fix}
  {stem}
  {leaf2}
  {leaf1}
  {chr(10).join("  " + g for g in grid).strip()}
</svg>
'''


def studio_logo_svg():
    icon = studio_icon_svg().split("\n", 2)[2].rsplit("</svg>", 1)[0]
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 160" width="760" height="160">
  <title>Phai Database Studio</title>
  <g transform="translate(8,8) scale(0.5625)">
  {icon}
  </g>
  <text x="172" y="86" font-family="Segoe UI, Leelawadee UI, sans-serif" font-size="58" font-weight="600" fill="{INK}">Phai <tspan fill="{RED}">Database</tspan> Studio</text>
  <text x="175" y="122" font-family="Segoe UI, Leelawadee UI, sans-serif" font-size="20" fill="#5f6f68">Small and fast, in Rust: phai-sql files, SQLite, MySQL and PostgreSQL</text>
</svg>
'''


# ----------------------------------------------------------------------------- PNG (Pillow)

def draw_cylinder(d, s, cx, top, bottom, rx, ry, body, top_fill, joint, side=None):
    S = lambda v: v * s
    d.rectangle((S(cx - rx), S(top), S(cx + rx), S(bottom)), fill=body)
    d.ellipse((S(cx - rx), S(bottom - ry), S(cx + rx), S(bottom + ry)), fill=body)
    if side:
        d.line((S(cx - rx * 0.72), S(top + ry * 0.9), S(cx - rx * 0.72), S(bottom + ry * 0.55)), fill=side, width=max(1, int(S(rx * 0.16))))
    for k in (1, 2):
        y = top + (bottom - top) * k / 3
        d.arc((S(cx - rx), S(y - ry), S(cx + rx), S(y + ry)), 0, 180, fill=joint, width=max(1, int(S(ry * 0.42))))
    d.ellipse((S(cx - rx), S(top - ry), S(cx + rx), S(top + ry)), fill=top_fill)


def draw_leaf(d, s, x, y, length, angle, width, fill):
    d.polygon([(a * s, b * s) for a, b in leaf_points(x, y, length, angle, width)], fill=fill)


def studio_icon_png(px):
    s = 4 * px / 256
    im = Image.new("RGBA", (4 * px, 4 * px), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((8 * s, 8 * s, 248 * s, 248 * s), radius=52 * s, fill=RED)
    draw_cylinder(d, s, 112, 92, 190, 60, 18, WHITE, WHITE, "#f3c4ca")
    d.line((112 * s, 92 * s, 120 * s, 72 * s, 130 * s, 58 * s), fill="#fde3e6", width=int(5 * s), joint="curve")
    draw_leaf(d, s, 122, 70, 42, -152, 11, "#8fd96a")
    draw_leaf(d, s, 128, 60, 66, -38, 18, "#b9f08f")
    gx, gy, gw, gh = 156, 150, 76, 60
    d.rounded_rectangle((gx * s, gy * s, (gx + gw) * s, (gy + gh) * s), radius=9 * s, fill=WHITE, outline=RED_DARK, width=int(5 * s))
    d.rounded_rectangle((gx * s, gy * s, (gx + gw) * s, (gy + 18) * s), radius=9 * s, fill=RED_DARK)
    d.rectangle((gx * s, (gy + 9) * s, (gx + gw) * s, (gy + 18) * s), fill=RED_DARK)
    d.line(((gx + gw / 2) * s, (gy + 18) * s, (gx + gw / 2) * s, (gy + gh) * s), fill=RED_DARK, width=int(4 * s))
    d.line((gx * s, (gy + 39) * s, (gx + gw) * s, (gy + 39) * s), fill=RED_DARK, width=int(4 * s))
    return im.resize((px, px), Image.LANCZOS)


def sql_mark_png(px):
    s = 4 * px / 128
    im = Image.new("RGBA", (4 * px, 4 * px), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    draw_cylinder(d, s, 60, 44, 104, 36, 11, RED, "#f7b3bb", RED_DARK, side=RED_LIGHT)
    d.line((60 * s, 44 * s, 63 * s, 32 * s, 72 * s, 22 * s), fill=RED_DARK, width=int(3 * s), joint="curve")
    draw_leaf(d, s, 66, 30, 26, -150, 7, LEAF_DARK)
    draw_leaf(d, s, 70, 24, 40, -38, 11, LEAF)
    return im.resize((px, px), Image.LANCZOS)


def studio_icon_small(px):
    """The program's icon for 16-48 pixels: the same tile and bamboo cylinder, simpler - two bold
    joints, a larger leaf, no stem; the table only from 30 pixels - drawn on a grid of `px`
    (8 times over, then scaled down), so its edges fall on whole pixels."""
    k = 8
    s = k * px / 32  # drawn on a 32-unit square
    im = Image.new("RGBA", (k * px, k * px), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0.5 * s, 0.5 * s, 31.5 * s, 31.5 * s), radius=7 * s, fill=RED)
    cx, top, bottom, rx, ry = 14, 12, 26, 9, 3
    d.rectangle(((cx - rx) * s, top * s, (cx + rx) * s, bottom * s), fill=WHITE)
    d.ellipse(((cx - rx) * s, (bottom - ry) * s, (cx + rx) * s, (bottom + ry) * s), fill=WHITE)
    for y in (top + 4.7, top + 9.4):
        d.arc(((cx - rx) * s, (y - ry) * s, (cx + rx) * s, (y + ry) * s), 0, 180, fill="#e58f99", width=max(1, round(1.4 * s)))
    d.ellipse(((cx - rx) * s, (top - ry) * s, (cx + rx) * s, (top + ry) * s), fill="#fde3e6")
    draw_leaf(d, s, 15.5, 9.5, 12, -40, 4.2, "#9fe36f")
    if px >= 30:
        gx, gy, gw, gh = 19.5, 18.5, 10.5, 8.5
        d.rounded_rectangle((gx * s, gy * s, (gx + gw) * s, (gy + gh) * s), radius=1.5 * s, fill=WHITE, outline=RED_DARK, width=round(1.1 * s))
        d.rectangle((gx * s, gy * s, (gx + gw) * s, (gy + 2.8) * s), fill=RED_DARK)
        d.line(((gx + gw / 2) * s, (gy + 2.8) * s, (gx + gw / 2) * s, (gy + gh) * s), fill=RED_DARK, width=round(0.9 * s))
        d.line((gx * s, (gy + 5.6) * s, (gx + gw) * s, (gy + 5.6) * s), fill=RED_DARK, width=round(0.9 * s))
    small = im.resize((px, px), Image.LANCZOS)
    # A touch of sharpening: a scaled-down edge otherwise goes soft at 16 to 24 pixels.
    from PIL import ImageFilter
    return small.filter(ImageFilter.UnsharpMask(radius=0.6, percent=60, threshold=0))


def write_ico(path, images):
    """A .ico of `images`, each its own size, as PNG inside (Windows Vista and later read it),
    so no size is scaled from another."""
    import io
    import struct
    blobs = []
    for im in images:
        b = io.BytesIO()
        im.save(b, format="PNG")
        blobs.append((im.size[0], b.getvalue()))
    head = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries = b""
    for n, data in blobs:
        entries += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    with open(path, "wb") as f:
        f.write(head + entries + b"".join(d for _, d in blobs))


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


if __name__ == "__main__":
    brand = HERE
    write(os.path.join(brand, "phai-sql-mark.svg"), sql_mark_svg())
    write(os.path.join(brand, "phai-sql-logo.svg"), sql_logo_svg())
    write(os.path.join(brand, "phai-dbstudio-icon.svg"), studio_icon_svg())
    write(os.path.join(brand, "phai-dbstudio-logo.svg"), studio_logo_svg())
    sql_mark_png(256).save(os.path.join(brand, "phai-sql-mark.png"))
    studio_icon_png(256).save(os.path.join(brand, "phai-dbstudio-icon.png"))
    # The program's icon: every size Windows asks for at 100% to 250% (16 ... 256), each drawn at
    # its own size - the small ones simpler and bolder, so they stay sharp on the taskbar.
    sizes = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256]
    images = [studio_icon_small(n) if n <= 48 else studio_icon_png(n) for n in sizes]
    for n, im in zip(sizes, images):
        if n in (16, 24, 32, 48):
            im.save(os.path.join(brand, f"phai-dbstudio-icon-{n}.png"))
    ico = os.path.join(os.path.dirname(ROOT), "phai-database-studio", "phai-dbstudio.ico")
    write_ico(ico, images)
    print("written")
