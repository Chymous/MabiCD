"""Builds app.ico and icon_64.rgba / icon_128.rgba from a source picture.

    python assets/make_icon.py <picture>

The picture gets rounded corners, a gold rim and a radial cooldown.
Needs Pillow.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).parent
S = 1024  # drawn large, then scaled down
LEFT = 0.375  # share of the cooldown still to go
GOLD = (212, 174, 100, 255)


def best(path):
    im = Image.open(path)
    if im.format == "ICO":
        im.size = max(im.info["sizes"])
    # Inset, so the rim doesn't cut into the picture; its corner colour fills the gap.
    im = im.convert("RGBA")
    inner = int(S * 0.86)
    out = Image.new("RGBA", (S, S), im.getpixel((im.width // 8, im.height // 8)))
    out.alpha_composite(im.resize((inner, inner), Image.LANCZOS), ((S - inner) // 2,) * 2)
    return out


def build(src):
    base = Image.new("RGBA", (S, S), (15, 15, 17, 255))
    base.alpha_composite(src)
    c, r = S / 2, S
    # Like the app's sweep: the dark part is what is left, ending at 12 o'clock.
    start = 270 - 360 * LEFT
    shade = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(shade).pieslice((c - r, c - r, c + r, c + r), start, 270, fill=(0, 0, 0, 165))
    base.alpha_composite(shade)
    d = ImageDraw.Draw(base)
    for a in (270, start):
        rad = math.radians(a)
        d.line((c, c, c + r * math.cos(rad), c + r * math.sin(rad)), fill=(255, 240, 205, 255), width=S // 44)
    box, radius = (0, 0, S - 1, S - 1), S // 6
    d.rounded_rectangle(box, radius, outline=GOLD, width=S // 24)
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle(box, radius, fill=255)
    out = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    out.paste(base, mask=mask)
    return out


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    icon = build(best(sys.argv[1]))
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    scaled = {n: icon.resize((n, n), Image.LANCZOS) for n in sizes}
    scaled[256].save(HERE / "app.ico", sizes=[(n, n) for n in sizes], append_images=[scaled[n] for n in sizes[:-1]])
    for n in (64, 128):
        (HERE / f"icon_{n}.rgba").write_bytes(scaled[n].tobytes())
    scaled[256].save(HERE / "icon_preview.png")
    print("wrote app.ico, icon_64.rgba, icon_128.rgba, icon_preview.png")
