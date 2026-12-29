# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy", "pillow", "scipy"]
# ///
"""Rechnet das Logo: drei Wellen, zum Kreis geschlossen, im Verhältnis 1 : 2 : 3 wie ein Ton mit seinen Obertönen.

Aufruf: uv run docs/logo/logo.py
Schreibt glimmertone.svg und glimmertone.png hierher und das Symbol nach crates/gt-app/glimmertone.ico. Kleine Größen haben weniger und
dickere Wellen, sonst verschwämmen sie.
"""

from pathlib import Path

import numpy as np
from PIL import Image
from scipy.spatial import cKDTree

HERE = Path(__file__).parent
ICON = HERE.parents[1] / "crates/gt-app/glimmertone.ico"

# Palette „Glut“ aus crates/gt-app/src/palette.rs.
STOPS = [(0, 0x020208), (0.18, 0x1A1038), (0.40, 0x6B1C6B), (0.62, 0xD1434F), (0.80, 0xFF9238), (1, 0xFFE9B8)]
CORNER = 0.42  # Rundung der Kachel, die von -1 bis 1 reicht
LIFT = 0.09  # nach oben heller, nach unten dunkler


def waves(size):
    """Radius, Ausschlag, Zahl der Wellen, halbe Strichstärke und Farbe, von außen nach innen. Zuletzt der Kern."""
    if size >= 48:
        return [(0.72, 0.055, 15, 0.022, 0.44), (0.52, 0.075, 10, 0.030, 0.60), (0.325, 0.060, 5, 0.040, 0.76), (0, 0, 0, 0.11, 0.94)]
    if size >= 22:
        return [(0.62, 0.09, 5, 0.060, 0.60), (0, 0, 0, 0.28, 0.92)]
    return [(0.65, 0.12, 5, 0.100, 0.62), (0, 0, 0, 0.30, 0.92)]


def linear(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def srgb(c):
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.clip(c, 1e-9, None) ** (1 / 2.4) - 0.055)


PLACES = [at for at, _ in STOPS]
COLORS = linear(np.array([[(rgb >> shift & 255) / 255 for shift in (16, 8, 0)] for _, rgb in STOPS]))


def palette(at):
    return np.stack([np.interp(np.clip(at, 0, 1), PLACES, COLORS[:, i]) for i in range(3)], -1)


def curve(radius, swing, count, points):
    turn = np.linspace(0, 2 * np.pi, points, endpoint=False)
    r = radius + swing * np.cos(count * turn)
    return np.c_[r * np.sin(turn), r * np.cos(turn)]


def draw(size, fine):
    """Zeichnet mit `fine` mal `fine` Punkten je Pixel."""
    n = size * fine
    axis = (np.arange(n) + 0.5) / n * 2 - 1
    x, down = np.meshgrid(axis, axis)
    y, pixel = -down, 2 / n
    color = palette(0.17 - 0.10 * np.clip(np.hypot(x, y) / 1.3, 0, 1))
    for radius, swing, count, half, at in waves(size):
        tree = cKDTree(curve(radius, swing, count, 1440 if radius else 1))
        beyond = tree.query(np.c_[x.ravel(), y.ravel()], workers=-1)[0].reshape(x.shape) - half
        cover = np.clip(0.5 - beyond / pixel, 0, 1)[..., None]
        glow = 0.30 * np.exp(-np.maximum(beyond, 0) / 0.09)[..., None]
        at = at + LIFT * y
        color = color * (1 - cover) + palette(at) * cover + palette(np.minimum(at, 0.8)) * glow * (1 - cover)
    corner = [abs(v) - (1 - CORNER) for v in (x, y)]
    outside = np.hypot(*(np.maximum(v, 0) for v in corner)) + np.minimum(np.maximum(*corner), 0) - CORNER
    alpha = np.clip(0.5 - outside / pixel, 0, 1)[..., None]

    def shrink(values):
        return values.reshape(size, fine, size, fine, -1).mean((1, 3))

    opaque = shrink(alpha)
    color = srgb(np.clip(shrink(color * alpha) / np.maximum(opaque, 1e-6), 0, 1))
    return Image.fromarray((np.concatenate([color, opaque], -1) * 255 + 0.5).astype("u1"), "RGBA")


def svg():
    def rgb(at):
        return "#" + "".join(f"{round(v * 255):02x}" for v in srgb(palette(np.array(at))))

    gradients, shapes = [], []
    for i, (radius, swing, count, half, at) in enumerate(waves(512)):
        reach = 256 * (radius + swing + half)
        gradients.append(
            f'<linearGradient id="w{i}" gradientUnits="userSpaceOnUse" x1="0" y1="{-reach:.1f}" x2="0" y2="{reach:.1f}">'
            f'<stop offset="0" stop-color="{rgb(at + LIFT * reach / 256)}"/>'
            f'<stop offset="1" stop-color="{rgb(at - LIFT * reach / 256)}"/></linearGradient>'
        )
        if radius:
            points = " ".join(f"{256 * px:.1f},{-256 * py:.1f}" for px, py in curve(radius, swing, count, 360))
            shapes.append(f'<polygon points="{points}" fill="none" stroke="url(#w{i})" stroke-width="{512 * half:.1f}" stroke-linejoin="round"/>')
        else:
            shapes.append(f'<circle r="{256 * half:.1f}" fill="url(#w{i})"/>')
    body = "\n    ".join(shapes)
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="-256 -256 512 512" role="img" aria-label="Glimmertone">
  <defs>
    <radialGradient id="tile" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="333"><stop offset="0" stop-color="{rgb(0.17)}"/><stop offset="1" stop-color="{rgb(0.07)}"/></radialGradient>
    {"\n    ".join(gradients)}
    <filter id="glow" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="16"/></filter>
  </defs>
  <rect x="-256" y="-256" width="512" height="512" rx="{256 * CORNER:.1f}" fill="url(#tile)"/>
  <g id="waves" filter="url(#glow)" opacity="0.75">
    {body}
  </g>
  <g>
    {body}
  </g>
</svg>
"""


if __name__ == "__main__":
    (HERE / "glimmertone.svg").write_text(svg(), encoding="utf-8", newline="\n")
    draw(512, 3).save(HERE / "glimmertone.png", optimize=True)
    icons = [draw(size, 4 if size > 100 else 8) for size in (256, 128, 96, 64, 48, 40, 32, 24, 20, 16)]
    icons[0].save(ICON, sizes=[icon.size for icon in icons], append_images=icons[1:])
