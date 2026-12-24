#!/usr/bin/env python3
"""TETHERLAB logo asset builder. Master geometry in 512-space; PIL supersample x4.
CIRCLE badge: teal gradient circle, white T inside a coin ring broken at
upper-right, tangent upward arrowhead. Transparent outside circle."""
from PIL import Image, ImageDraw, ImageFont
import numpy as np, math, os

ROOT = os.path.dirname(os.path.abspath(__file__))
S, N = 4, 512 * 4
TEAL, TEAL2, DEEP = '#14b8a6', '#0d9488', '#0b7264'
# locked geometry (512 space)
RING_C, RING_R, RING_W = (256, 260), 170, 37     # outer r170, stroke 37, centreline 151.5
GAP_C, GAP = -22, 48                              # gap centre deg / width deg
ARROW = [(418.4, 131.8), (440.0, 232.5), (357.8, 215.0)]  # tip, base-r, base-l
T_BAR, T_STEM, T_R = (168, 186, 344, 232), (232, 186, 280, 364), 11

def hexc(h): return tuple(int(h[i:i+2], 16) for i in (1, 3, 5))

def gradient_bg(rounded=True):
    y, x = np.mgrid[0:N, 0:N]; t = (x + y) / (2 * N)
    stops = [(0, hexc(TEAL)), (0.55, hexc(TEAL2)), (1, hexc(DEEP))]
    img = np.zeros((N, N, 3), float)
    for (t0, c0), (t1, c1) in zip(stops, stops[1:]):
        m = (t >= t0) & (t <= t1); f = np.clip((t - t0) / (t1 - t0), 0, 1)[..., None]
        img[m] = (np.array(c0) * (1 - f) + np.array(c1) * f)[m]
    d = np.sqrt((x - 0.20 * N) ** 2 + (y - 0.10 * N) ** 2) / (0.85 * N)
    img += (np.clip(1 - d, 0, 1) ** 2 * 17)[..., None]          # soft top-left light
    im = Image.fromarray(np.clip(img, 0, 255).astype('uint8')).convert('RGBA')
    if rounded:  # CIRCLE badge, transparent outside
        mask = Image.new('L', (N, N), 0)
        ImageDraw.Draw(mask).ellipse([0, 0, N - 1, N - 1], fill=255)
        im.putalpha(mask)
    return im

def draw_mark(d, color=(255, 255, 255, 255)):
    cx, cy = RING_C[0] * S, RING_C[1] * S; R, w = RING_R * S, RING_W * S
    start, end = GAP_C + GAP / 2, GAP_C - GAP / 2 + 360
    d.arc([cx - R, cy - R, cx + R, cy + R], start=start, end=end, fill=color, width=w)
    for a in (start, end):                                        # round caps
        px = cx + (R - w / 2) * math.cos(math.radians(a)); py = cy + (R - w / 2) * math.sin(math.radians(a))
        d.ellipse([px - w / 2, py - w / 2, px + w / 2, py + w / 2], fill=color)
    d.polygon([(x * S, y * S) for x, y in ARROW], fill=color)
    for box in (T_BAR, T_STEM):
        d.rounded_rectangle([v * S for v in box], radius=T_R * S, fill=color)

def master(rounded=True):
    im = gradient_bg(rounded)
    ov = Image.new('RGBA', (N, N), (0, 0, 0, 0)); draw_mark(ImageDraw.Draw(ov))
    im.alpha_composite(ov)
    if rounded:                                                   # hairline inner edge
        st = Image.new('RGBA', (N, N), (0, 0, 0, 0))
        ImageDraw.Draw(st).ellipse([3*S, 3*S, N-3*S-1, N-3*S-1],
                                             outline=(255, 255, 255, 34), width=2*S)
        im.alpha_composite(st)
    return im

def mark_only(color=(255, 255, 255, 255)):
    im = Image.new('RGBA', (N, N), (0, 0, 0, 0)); draw_mark(ImageDraw.Draw(im), color); return im

def master_small():
    im = gradient_bg(True); ov = Image.new('RGBA', (N, N), (0, 0, 0, 0)); d = ImageDraw.Draw(ov)
    cx, cy, R, w = 256*S, 260*S, 176*S, 46*S
    d.ellipse([cx-R, cy-R, cx+R, cy+R], outline=(255,255,255,255), width=w)
    d.rounded_rectangle([164*S, 182*S, 348*S, 238*S], radius=12*S, fill=(255,255,255,255))
    d.rounded_rectangle([229*S, 182*S, 283*S, 368*S], radius=12*S, fill=(255,255,255,255))
    im.alpha_composite(ov); return im

def save(im, path, size=None):
    out = im.resize((size, size), Image.LANCZOS) if size else im
    out.save(os.path.join(ROOT, path)); print(path, out.size)

# ---------- SVGs ----------
ICON_SVG = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" role="img" aria-label="TETHERLAB">
  <title>TETHERLAB</title>
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="{TEAL}"/><stop offset="0.55" stop-color="{TEAL2}"/><stop offset="1" stop-color="{DEEP}"/>
    </linearGradient>
    <radialGradient id="hl" cx="0.2" cy="0.1" r="0.85">
      <stop offset="0" stop-color="#ffffff" stop-opacity="0.16"/><stop offset="1" stop-color="#ffffff" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <circle cx="256" cy="256" r="256" fill="url(#g)"/>
  <circle cx="256" cy="256" r="256" fill="url(#hl)"/>
  <g fill="#ffffff">
    <path d="M407.4 265.3 A151.5 151.5 0 1 1 361.2 151" fill="none" stroke="#ffffff" stroke-width="37" stroke-linecap="round"/>
    <polygon points="418.4,131.8 440,232.5 357.8,215"/>
    <rect x="168" y="186" width="176" height="46" rx="11"/>
    <rect x="232" y="186" width="48" height="178" rx="11"/>
  </g>
  <circle cx="256" cy="256" r="253" fill="none" stroke="#ffffff" stroke-opacity="0.14" stroke-width="2"/>
</svg>
'''
MARK_SVG = '''<g fill="{c}">
    <path d="M407.4 265.3 A151.5 151.5 0 1 1 361.2 151" fill="none" stroke="{c}" stroke-width="37" stroke-linecap="round"/>
    <polygon points="418.4,131.8 440,232.5 357.8,215"/>
    <rect x="168" y="186" width="176" height="46" rx="11"/>
    <rect x="232" y="186" width="48" height="178" rx="11"/>
  </g>'''

def wordmark_svg(main, lab, width):
    inner = ICON_SVG.split('\n', 1)[1].rsplit('</svg>', 1)[0]
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 160" role="img" aria-label="TETHERLAB">
  <title>TETHERLAB</title>
  <g transform="scale(0.3125)">{inner}</g>
  <text x="196" y="104" font-family="'Space Grotesk','Inter',system-ui,sans-serif" font-size="76" font-weight="700" letter-spacing="5" fill="{main}">TETHER<tspan fill="{lab}">LAB</tspan></text>
</svg>
'''

# ---------- fonts (Space Grotesk from landing assets if convertible) ----------
def load_font(size):
    ttf = '/tmp/space-grotesk-700.ttf'
    if not os.path.exists(ttf):
        try:
            from fontTools.ttLib import TTFont
            src = os.path.join(ROOT, '../../apps/landing/assets/fonts/space-grotesk-latin-700-normal.woff2')
            f = TTFont(src); f.flavor = None; f.save(ttf)
        except Exception as e:
            print('font convert fallback:', e)
    path = ttf if os.path.exists(ttf) else '/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf'
    return ImageFont.truetype(path, size)

def tracked(d, xy, text, font, fill, tracking=0):
    x, y = xy
    for ch in text:
        d.text((x, y), ch, font=font, fill=fill); x += d.textlength(ch, font=font) + tracking
    return x - tracking

def wordmark_png(icon512, main, lab, h=160):
    scale = h / 160; font = load_font(int(76 * scale))
    tmp = ImageDraw.Draw(Image.new('RGBA', (10, 10)))
    w_text = sum(tmp.textlength(c, font=font) for c in 'TETHERLAB') + 5 * scale * 8
    W = int(196 * scale + w_text + 8)
    im = Image.new('RGBA', (W, h), (0, 0, 0, 0))
    im.alpha_composite(icon512.resize((h, h), Image.LANCZOS), (0, 0))
    d = ImageDraw.Draw(im)
    x = tracked(d, (196 * scale, 104 * scale - 76 * scale * 0.82), 'TETHER', font, main, 5 * scale)
    tracked(d, (x + 5 * scale, 104 * scale - 76 * scale * 0.82), 'LAB', font, lab, 5 * scale)
    return im

def main():
    m = master(True); full = master(False)
    icon512 = m.resize((512, 512), Image.LANCZOS)
    small = master_small()
    for sz in (512, 192, 180, 96, 72, 48, 32, 16):
        save(small if sz <= 16 else m, f'tetherlab-icon-{sz}.png', sz)
    save(full, 'tetherlab-icon-512-fullbleed.png', 512)
    save(mark_only(), 'tetherlab-mark-white-512.png', 512)
    save(mark_only(hexc(TEAL2) + (255,)), 'tetherlab-mark-teal-512.png', 512)
    # adaptive foreground: mark bbox scaled into 264px safe zone of 432 canvas
    mk = mark_only(); bbox = mk.getbbox(); crop = mk.crop(bbox)
    k = 264 / max(crop.size); fg = crop.resize((round(crop.width * k), round(crop.height * k)), Image.LANCZOS)
    canvas = Image.new('RGBA', (432, 432), (0, 0, 0, 0))
    canvas.alpha_composite(fg, ((432 - fg.width) // 2, (432 - fg.height) // 2))
    canvas.save(os.path.join(ROOT, 'android/ic_launcher_foreground-432.png')); print('adaptive fg', fg.size)
    # android densities: square = rounded tile, round = circle-masked full bleed
    circle = Image.new('L', (N, N), 0); ImageDraw.Draw(circle).ellipse([0, 0, N - 1, N - 1], fill=255)
    rnd = full.copy(); rnd.putalpha(circle)
    for name, sz in [('mdpi', 48), ('hdpi', 72), ('xhdpi', 96), ('xxhdpi', 144), ('xxxhdpi', 192)]:
        os.makedirs(os.path.join(ROOT, f'android/mipmap-{name}'), exist_ok=True)
        save(m, f'android/mipmap-{name}/ic_launcher.png', sz)
        save(rnd, f'android/mipmap-{name}/ic_launcher_round.png', sz)
    # ICO multi-size
    import io, struct
    pngs = []
    for sz in (16, 24, 32, 48, 64, 128, 256):
        buf = io.BytesIO(); (small if sz <= 24 else m).resize((sz, sz), Image.LANCZOS).save(buf, 'PNG')
        pngs.append((sz, buf.getvalue()))
    hdr = struct.pack('<HHH', 0, 1, len(pngs)); off = 6 + 16 * len(pngs); entries = b''; data = b''
    for sz, png in pngs:
        entries += struct.pack('<BBBBHHII', sz % 256, sz % 256, 0, 0, 1, 32, len(png), off)
        data += png; off += len(png)
    open(os.path.join(ROOT, 'tetherlab.ico'), 'wb').write(hdr + entries + data)
    print('tetherlab.ico', [s for s, _ in pngs])
    # SVGs (wordmark width measured from real font)
    open(os.path.join(ROOT, 'tetherlab-icon.svg'), 'w').write(ICON_SVG)
    wm = wordmark_png(icon512, (15, 23, 42, 255), hexc(TEAL2) + (255,))
    width = round(wm.width / (160 / 160))  # px at h=160 == svg units
    for fn, main_c, lab_c in [('tetherlab-wordmark.svg', '#0f172a', TEAL2),
                              ('wordmark-dark.svg', '#0f172a', TEAL2),
                              ('wordmark-white.svg', '#ffffff', '#2dd4bf')]:
        open(os.path.join(ROOT, fn), 'w').write(wordmark_svg(main_c, lab_c, width)); print(fn, width)
    wm.save(os.path.join(ROOT, 'wordmark-dark.png'))
    wordmark_png(icon512, (255, 255, 255, 255), (45, 212, 191, 255)).save(os.path.join(ROOT, 'wordmark-white.png'))
    sheet(icon512, small.resize((512,512), Image.LANCZOS))

def sheet(icon512, small512):
    W, H = 1680, 1240
    im = Image.new('RGB', (W, H), (13, 17, 23)); d = ImageDraw.Draw(im)
    f_h, f_l, f_s = load_font(34), load_font(20), load_font(17)
    d.text((56, 40), 'TETHERLAB - logo sheet', font=f_h, fill=(255, 255, 255))
    d.text((56, 88), 'CIRCLE badge - T in coin ring, upward arrowhead in the break  |  #14b8a6 to #0d9488 to #0b7264', font=f_l, fill=(148, 163, 184))
    # dark row: big + actual sizes
    im.paste(icon512.resize((300, 300), Image.LANCZOS), (56, 140), icon512.resize((300, 300), Image.LANCZOS))
    x = 410
    for sz in (192, 96, 48, 32, 16):
        s = (small512 if sz <= 16 else icon512).resize((sz, sz), Image.LANCZOS); im.paste(s, (x, 140 + (192 - sz)), s)
        d.text((x, 348), f'{sz}px', font=f_s, fill=(148, 163, 184)); x += sz + 44
    big16 = small512.resize((16, 16), Image.LANCZOS).resize((128, 128), Image.NEAREST)
    im.paste(big16, (x + 10, 204), big16); d.text((x + 10, 348), '16px x8', font=f_s, fill=(148, 163, 184))
    wm_w = wordmark_png(icon512, (255, 255, 255, 255), (45, 212, 191, 255), h=110)
    im.paste(wm_w, (56, 470), wm_w)
    # white band
    d.rectangle([0, 640, W, 1006], fill=(255, 255, 255))
    s192 = icon512.resize((160, 160), Image.LANCZOS); im.paste(s192, (56, 676), s192)
    x = 300
    for sz in (96, 48, 32, 16):
        s = (small512 if sz <= 16 else icon512).resize((sz, sz), Image.LANCZOS); im.paste(s, (x, 690 + (96 - sz)), s)
        d.text((x, 800), f'{sz}px', font=f_s, fill=(100, 116, 139)); x += sz + 40
    wm_d = wordmark_png(icon512, (15, 23, 42, 255), hexc(TEAL2) + (255,), h=110)
    im.paste(wm_d, (56, 872), wm_d)
    # phone home-screen mock (right of white band + below)
    px, py, pw, ph = 1120, 660, 500, 540
    d.rounded_rectangle([px, py, px + pw, py + ph], radius=44, fill=(17, 24, 39), outline=(51, 65, 85), width=3)
    d.text((px + 36, py + 26), '9:41', font=f_l, fill=(255, 255, 255))
    generics = [(59,130,246),(168,85,247),(34,197,94),(249,115,22),(236,72,153),(234,179,8),(100,116,139)]
    labels = ['Mail', 'Play', 'Chat', 'Music', 'Photos', 'Weather', 'Settings']
    cells = [(None, 'TETHERLAB')] + list(zip(generics, labels))
    for i, (g, lab) in enumerate(cells):
        cx = px + 42 + (i % 4) * 112; cy = py + 86 + (i // 4) * 150
        if g is None:
            s = icon512.resize((84, 84), Image.LANCZOS); im.paste(s, (cx, cy), s)
        else:
            d.rounded_rectangle([cx, cy, cx + 84, cy + 84], radius=20, fill=g)
            mx, my, wh = cx + 42, cy + 42, (255, 255, 255)
            if i == 1: d.rounded_rectangle([mx-22, my-15, mx+22, my+15], radius=4, outline=wh, width=5); d.line([mx-22, my-13, mx, my+4, mx+22, my-13], fill=wh, width=5)
            elif i == 2: d.polygon([(mx-13, my-19), (mx-13, my+19), (mx+20, my)], fill=wh)
            elif i == 3: d.rounded_rectangle([mx-23, my-17, mx+23, my+13], radius=9, fill=wh); d.polygon([(mx-10, my+11), (mx-10, my+24), (mx+6, my+11)], fill=wh)
            elif i == 4: d.ellipse([mx-20, my+2, mx-2, my+20], fill=wh); d.line([mx-3, my+11, mx-3, my-20, mx+18, my-14], fill=wh, width=6)
            elif i == 5: d.polygon([(mx-24, my+18), (mx-4, my-8), (mx+8, my+6), (mx+15, my-3), (mx+24, my+18)], fill=wh); d.ellipse([mx+8, my-22, mx+22, my-8], fill=wh)
            elif i == 6: d.ellipse([mx-15, my-15, mx+15, my+15], fill=wh)
            else: d.ellipse([mx-19, my-19, mx+19, my+19], outline=wh, width=7); d.ellipse([mx-6, my-6, mx+6, my+6], fill=wh)
        tw = d.textlength(lab, font=f_s)
        d.text((cx + 42 - tw / 2, cy + 92), lab, font=f_s, fill=(226, 232, 240))
    d.rounded_rectangle([px + 170, py + ph - 58, px + pw - 170, py + ph - 34], radius=12, fill=(30, 41, 59))
    d.text((56, 1046), 'Adaptive icon: foreground 432 (mark in 264 safe zone) + background #0d9488', font=f_l, fill=(148, 163, 184))
    d.text((56, 1082), 'Files: docs/branding/ - SVG master, PNG 16-512, ICO, android/mipmap-*', font=f_l, fill=(148, 163, 184))
    im.save(os.path.join(ROOT, 'logo-sheet.png')); print('logo-sheet.png', im.size)

if __name__ == '__main__':
    main()
