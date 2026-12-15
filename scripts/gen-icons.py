#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build the tray icons and the app icon source from the blink(1) drawing
(app/art/blink1.png, the Blink1Control2 icon). Needs Pillow.

Tray icons are macOS template images: only alpha matters, 22 pt at 2x.
After running this, regenerate the app icon set in app/:
    cargo tauri icon app-icon.png
"""
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFilter

APP = Path(__file__).resolve().parent.parent / "app"
ICONS = APP / "src-tauri" / "icons"
TRAY = 44
BLACK = (0, 0, 0)

art = Image.open(APP / "art" / "blink1.png").convert("RGBA")
art = art.crop(art.getbbox())


def fit(img, box):
    w, h = img.size
    scale = min(box / w, box / h)
    return img.resize((round(w * scale), round(h * scale)), Image.LANCZOS)


def template(alpha):
    """Black image with the given alpha, centered on a tray-sized canvas."""
    small = fit(alpha, TRAY - 2)
    out = Image.new("RGBA", (TRAY, TRAY), (0, 0, 0, 0))
    layer = Image.new("RGBA", small.size, BLACK + (255,))
    layer.putalpha(small)
    out.alpha_composite(layer, ((TRAY - small.width) // 2, (TRAY - small.height) // 2))
    return out


def scale_alpha(img, k):
    out = img.copy()
    out.putalpha(img.getchannel("A").point(lambda a: round(a * k)))
    return out


shape = art.getchannel("A")
dark = art.convert("L").point(lambda v: 255 - v)
# The drawing's outlines are hairlines at tray size, so fatten them.
lines = dark.point(lambda v: 255 if v > 190 else 0).filter(ImageFilter.MaxFilter(13))
fills = dark.point(lambda v: round(v * 0.55))
outline = ImageChops.multiply(ImageChops.lighter(lines, fills), shape)

listening = template(outline)
sound = template(shape)
off = scale_alpha(listening, 0.4)

warning = scale_alpha(listening, 0.45)
d = ImageDraw.Draw(warning)
d.polygon([(30, 18), (44, 43), (16, 43)], fill=(0, 0, 0, 0))  # clear a gap
d.polygon([(30, 22), (41, 41), (19, 41)], fill=BLACK + (255,))
d.rectangle([29, 28, 31, 35], fill=(0, 0, 0, 0))
d.rectangle([29, 37, 31, 39], fill=(0, 0, 0, 0))

ICONS.mkdir(parents=True, exist_ok=True)
listening.save(ICONS / "tray-listening.png")
sound.save(ICONS / "tray-sound.png")
listening.save(ICONS / "tray-sound-alt.png")
off.save(ICONS / "tray-idle.png")
warning.save(ICONS / "tray-warning.png")

# Windows tray icons: the taskbar can be dark or light and has no
# template images, so these are in color.
WIN = 32
ORANGE = (255, 130, 20, 255)
ARCS = (230, 90, 0, 255)  # deeper than the glow, or the arcs vanish in it


def win_canvas():
    return Image.new("RGBA", (WIN, WIN), (0, 0, 0, 0))


def win_art(box=WIN):
    out = win_canvas()
    small = fit(art, box)
    out.alpha_composite(small, ((WIN - small.width) // 2, (WIN - small.height) // 2))
    return out


win_listening = win_art()


def win_sound_icon():
    """The app icon's glow and arcs, drawn big and scaled down."""
    k = 8
    n = WIN * k
    c = n // 2
    big = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(big)
    for start in (20, 110, 200, 290):
        d.arc([2, 2, n - 3, n - 3], start=start, end=start + 50, fill=ARCS, width=3 * k)
    glow = Image.new("RGBA", (n, n), ORANGE[:3] + (0,))
    r = 10 * k
    ImageDraw.Draw(glow).ellipse([c - r, c - r, c + r, c + r], fill=ORANGE)
    big.alpha_composite(glow.filter(ImageFilter.GaussianBlur(2 * k)))
    out = big.resize((WIN, WIN), Image.LANCZOS)
    out.alpha_composite(win_art(22))
    return out


win_sound = win_sound_icon()
win_warning = scale_alpha(win_listening, 0.55)
d = ImageDraw.Draw(win_warning)
d.polygon([(21, 13), (31, 31), (11, 31)], fill=(255, 200, 0, 255), outline=BLACK + (255,))
d.rectangle([20, 19, 21, 25], fill=BLACK + (255,))
d.rectangle([20, 27, 21, 28], fill=BLACK + (255,))

win_listening.save(ICONS / "tray-win-listening.png")
win_sound.save(ICONS / "tray-win-sound.png")
win_listening.save(ICONS / "tray-win-sound-alt.png")
scale_alpha(win_listening, 0.4).save(ICONS / "tray-win-idle.png")
win_warning.save(ICONS / "tray-win-warning.png")

# App icon: the blink(1) lit up, with waves going out from it.
S = 1024
C = S // 2
GLOW = ORANGE[:3]

icon = Image.new("RGBA", (S, S), (0, 0, 0, 0))
ImageDraw.Draw(icon).rounded_rectangle([64, 64, 960, 960], radius=200, fill=(246, 246, 248, 255))

arcs = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(arcs)
for r, alpha in ((255, 255), (325, 180), (395, 105)):
    for start in (20, 110, 200, 290):
        d.arc([C - r, C - r, C + r, C + r], start=start, end=start + 50,
              fill=ARCS[:3] + (alpha,), width=36)
icon.alpha_composite(arcs)

# same RGB under the transparent part, or the blur fades toward black
glow = Image.new("RGBA", (S, S), GLOW + (0,))
ImageDraw.Draw(glow).ellipse([C - 250, C - 250, C + 250, C + 250], fill=GLOW + (230,))
icon.alpha_composite(glow.filter(ImageFilter.GaussianBlur(60)))

big = fit(art, 480)
icon.alpha_composite(big, ((S - big.width) // 2, (S - big.height) // 2))
icon.save(APP / "app-icon.png")
