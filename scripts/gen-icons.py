#!/usr/bin/env python3
"""Draw the placeholder tray icons and app icon source (needs Pillow).

Tray icons are macOS template images: black + alpha, 22 pt at 2x.
After changing the app icon, run in app/:  cargo tauri icon app-icon.png
"""
from pathlib import Path
from PIL import Image, ImageDraw

APP = Path(__file__).resolve().parent.parent / "app"
ICONS = APP / "src-tauri" / "icons"
SS = 8  # supersample, for antialiasing
BLACK = (0, 0, 0, 255)
CLEAR = (0, 0, 0, 0)


def canvas(size):
    img = Image.new("RGBA", (size * SS, size * SS), CLEAR)
    return img, ImageDraw.Draw(img)


def save(img, size, path):
    img.resize((size, size), Image.LANCZOS).save(path)


def disc(d, cx, cy, r, **kw):
    d.ellipse([(cx - r) * SS, (cy - r) * SS, (cx + r) * SS, (cy + r) * SS], **kw)


def tray(name, draw):
    img, d = canvas(44)
    draw(d)
    save(img, 44, ICONS / f"tray-{name}.png")


def ring(d, r=15, w=3):
    disc(d, 22, 22, r, outline=BLACK, width=w * SS)


def idle(d):
    ring(d)


def listening(d):
    ring(d)
    disc(d, 22, 22, 6, fill=BLACK)


def sound(d):
    disc(d, 22, 22, 19, fill=BLACK)


def sound_alt(d):
    ring(d, r=19, w=3)
    disc(d, 22, 22, 11, fill=BLACK)


def warning(d):
    pts = [(22, 4), (41, 38), (3, 38)]
    d.polygon([(x * SS, y * SS) for x, y in pts], fill=BLACK)
    d.rounded_rectangle([20 * SS, 15 * SS, 24 * SS, 28 * SS], radius=2 * SS, fill=CLEAR)
    disc(d, 22, 33, 2.4, fill=CLEAR)


def app_icon():
    size = 1024
    img = Image.new("RGBA", (size, size), CLEAR)
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([64, 64, 960, 960], radius=200, fill=(24, 26, 32, 255))
    for r, g in [(330, 60), (260, 105), (190, 175), (130, 255)]:
        d.ellipse([512 - r, 512 - r, 512 + r, 512 + r], fill=(g, g, g, 255))
    img.save(APP / "app-icon.png")


ICONS.mkdir(parents=True, exist_ok=True)
for name, fn in [("idle", idle), ("listening", listening), ("sound", sound),
                 ("sound-alt", sound_alt), ("warning", warning)]:
    tray(name, fn)
app_icon()
