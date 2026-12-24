#!/usr/bin/env python3
"""Generate the TetherLab app icon: assets/icon.ico + assets/icon.png.

Matches the in-app logo mark (ui/app.slint): a rounded square in
Theme.accent (light #0d9488, packages/design-system --accent) with a
white "₮" glyph centred, corner radius ~23% of the box
(52px box / 12px radius on the sign-in screen).

The glyph is drawn geometrically (stem + two cross bars) instead of
rendered from a font so it stays crisp at 16px. Regenerate with:

    python3 assets/generate-icon.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

ACCENT = (0x0D, 0x94, 0x88, 0xFF)  # Theme.accent (light) / --accent
WHITE = (0xFF, 0xFF, 0xFF, 0xFF)
SIZES = [16, 32, 48, 64, 128, 256]
MASTER = 2048


def render_master() -> Image.Image:
    img = Image.new("RGBA", (MASTER, MASTER), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    s = MASTER
    # Rounded square, radius 23% (12/52 in the UI mark).
    d.rounded_rectangle([0, 0, s - 1, s - 1], radius=int(s * 0.23), fill=ACCENT)
    # White ₮: vertical stem + two horizontal bars.
    stem_w = s * 0.105
    cx = s / 2
    d.rectangle([cx - stem_w / 2, s * 0.255, cx + stem_w / 2, s * 0.745], fill=WHITE)
    bar_h = s * 0.095
    for top in (0.325, 0.465):
        d.rectangle([s * 0.255, s * top, s * 0.745, s * top + bar_h], fill=WHITE)
    return img


def main() -> None:
    here = Path(__file__).resolve().parent
    master = render_master()
    frames = [master.resize((n, n), Image.LANCZOS) for n in SIZES]
    # Multi-size ICO, PNG-compressed entries (Vista+ / all modern Windows).
    frames[-1].save(
        here / "icon.ico",
        format="ICO",
        sizes=[(n, n) for n in SIZES],
        append_images=frames[:-1],
    )
    # 256px PNG for the Slint runtime window icon (Linux + Windows taskbar).
    frames[-1].save(here / "icon.png", format="PNG")
    print("wrote", here / "icon.ico", "and", here / "icon.png")


if __name__ == "__main__":
    main()
