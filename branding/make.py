"""Draws the Source Render Lab icon and lockup from one set of shapes: icon.svg, PNGs and icon.ico.

The mark: a flask filled with frames that fade toward the top, the samples a blurred frame adds up.
Run `python3 branding/make.py` after changing a shape; every file here is written from it.
"""

import os

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
TILE = "#15171c"
GLASS = "#e8e8e8"
ORANGE = "#f28c28"
INK = "#15171c"
FONT = "/usr/share/fonts/truetype/ubuntu/UbuntuSans[wdth,wght].ttf"


def mix(a, b, t):
    """Colour a laid over b at opacity t, as a solid colour (the bars sit on the plain tile)."""
    pa = [int(a[i : i + 2], 16) for i in (1, 3, 5)]
    pb = [int(b[i : i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(x * t + y * (1 - t)):02x}" for x, y in zip(pa, pb))


# Shapes on a 128-unit tile. The small design (16 and 32 px) has fewer, thicker parts:
# thin bars and a hairline outline turn to grey mush that small.
FULL = {
    "radius": 26,
    "stroke": 5,
    "flask": [(54, 20), (54, 54), (23, 110), (105, 110), (74, 54), (74, 20)],
    "rim": ((47, 20), (81, 20)),
    "bars": [(34, 98, 60, 8, 1.0), (40, 87, 48, 8, 0.6), (46, 76, 36, 8, 0.35), (52, 65, 24, 8, 0.18)],
}
SMALL = {
    "radius": 26,
    "stroke": 11,
    "flask": [(52, 16), (52, 52), (18, 112), (110, 112), (76, 52), (76, 16)],
    "rim": ((42, 16), (86, 16)),
    "bars": [(38, 90, 52, 14, 1.0), (48, 70, 32, 13, 0.45)],
}


def bars(d):
    return [(x, y, w, h, mix(ORANGE, TILE, a)) for x, y, w, h, a in d["bars"]]


def svg(d):
    pts = " ".join(f"L{x},{y}" for x, y in d["flask"])[1:]
    (rx1, ry), (rx2, _) = d["rim"]
    rects = "".join(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="2" fill="{c}"/>' for x, y, w, h, c in bars(d))
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">'
        f'<rect width="128" height="128" rx="{d["radius"]}" fill="{TILE}"/>{rects}'
        f'<path d="M{pts}" fill="none" stroke="{GLASS}" stroke-width="{d["stroke"]}" stroke-linejoin="round"/>'
        f'<line x1="{rx1}" y1="{ry}" x2="{rx2}" y2="{ry}" stroke="{GLASS}" stroke-width="{d["stroke"]}" '
        'stroke-linecap="round"/></svg>\n'
    )


def icon(d, size):
    """The tile at size px: drawn 8 times larger, then shrunk, for smooth edges."""
    k = size * 8 / 128
    im = Image.new("RGBA", (size * 8, size * 8), (0, 0, 0, 0))
    g = ImageDraw.Draw(im)
    g.rounded_rectangle((0, 0, size * 8 - 1, size * 8 - 1), radius=d["radius"] * k, fill=TILE)
    for x, y, w, h, c in bars(d):
        g.rounded_rectangle((x * k, y * k, (x + w) * k, (y + h) * k), radius=2 * k, fill=c)
    s = round(d["stroke"] * k)
    pts = [(x * k, y * k) for x, y in d["flask"]]
    g.line(pts, fill=GLASS, width=s, joint="curve")
    for x, y in pts[1:-1]:
        g.ellipse((x - s / 2, y - s / 2, x + s / 2, y + s / 2), fill=GLASS)
    (rx1, ry), (rx2, _) = d["rim"]
    g.line([(rx1 * k, ry * k), (rx2 * k, ry * k)], fill=GLASS, width=s)
    for x in (rx1, rx2):
        g.ellipse((x * k - s / 2, ry * k - s / 2, x * k + s / 2, ry * k + s / 2), fill=GLASS)
    return im.resize((size, size), Image.LANCZOS)


def lockup(text_colour):
    """The icon with the name beside it, at twice the size it's shown (sharp on high-density screens)."""
    h = 256
    font = ImageFont.truetype(FONT, 132)
    font.set_variation_by_axes([100, 600])  # full width, semi-bold
    name = "Source Render Lab"
    w = h + 56 + round(font.getlength(name))
    im = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    im.paste(icon(FULL, h), (0, 0))
    g = ImageDraw.Draw(im)
    g.text((h + 56, h / 2), name, font=font, fill=text_colour, anchor="lm")
    return im


def main():
    with open(os.path.join(HERE, "icon.svg"), "w") as f:
        f.write(svg(FULL))
    with open(os.path.join(HERE, "icon-small.svg"), "w") as f:
        f.write(svg(SMALL))
    sizes = {s: icon(SMALL if s <= 32 else FULL, s) for s in (16, 24, 32, 48, 64, 128, 256)}
    for s in (32, 64, 256):
        sizes[s].save(os.path.join(HERE, f"icon-{s}.png"))
    big = sizes[256]
    big.save(
        os.path.join(HERE, "icon.ico"),
        sizes=[(s, s) for s in sizes],
        append_images=[sizes[s] for s in sizes if s != 256],
    )
    lockup(GLASS).save(os.path.join(HERE, "lockup-dark.png"))
    lockup(INK).save(os.path.join(HERE, "lockup-light.png"))


if __name__ == "__main__":
    main()
