"""Draws assets/app.ico: a broom that has just swept, on emerald. Needs Pillow and numpy."""
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

def cubic(a, b, c, d, n=40):
    for i in range(n + 1):
        t = i / n; u = 1 - t
        yield tuple(u**3 * a[k] + 3*u*u*t * b[k] + 3*u*t*t * c[k] + t**3 * d[k] for k in (0, 1))

def squircle(w, r):
    h = w / 2; e = max(min(r * 1.5, h), r); c = e * ((8 * .29289 * r / e - 1) / 3)
    p = []
    p += cubic((w-e, 0), (w-c, 0), (w, c), (w, e)); p += cubic((w, w-e), (w, w-c), (w-c, w), (w-e, w))
    p += cubic((e, w), (c, w), (0, w-c), (0, w-e)); p += cubic((0, e), (0, c), (c, 0), (e, 0))
    return p

# Handle, four bristles from light to dark, collar: outlines on a 44 by 44 square. BROOM in src/ui/icons.rs is the same on 24 by 24.
BROOM = [
    ((255, 255, 255),
     [((22.13, 21.75), (25.73, 16.99), (29.33, 12.23), (32.93, 7.47)), ((32.93, 7.47), (33.29, 6.98), (33.98, 6.87), (34.47, 7.23)), ((34.47, 7.23), (34.96, 7.59), (35.07, 8.27), (34.71, 8.77)), ((34.71, 8.77), (31.3, 13.66), (27.89, 18.56), (24.47, 23.45)), ((24.47, 23.45), (23.69, 22.88), (22.91, 22.32), (22.13, 21.75))]),
    ((255, 255, 255),
     [((17.8, 22.68), (18.39, 23.11), (18.99, 23.55), (19.58, 23.98)), ((19.58, 23.98), (16.44, 27.92), (12.91, 29.51), (9.53, 31.51)), ((9.53, 31.51), (8.16, 31.96), (6.37, 29.3), (6.38, 27.86)), ((6.38, 27.86), (10.41, 26.74), (14.81, 26.17), (17.8, 22.68))]),
    ((226, 246, 238),
     [((19.58, 23.98), (20.17, 24.41), (20.77, 24.84), (21.36, 25.27)), ((21.36, 25.27), (18.19, 29.51), (15.61, 32), (12.98, 34.76)), ((12.98, 34.76), (11.61, 35.21), (9.53, 32.95), (9.53, 31.51)), ((9.53, 31.51), (12.91, 29.51), (16.44, 27.92), (19.58, 23.98))]),
    ((196, 235, 220),
     [((21.36, 25.27), (21.95, 25.7), (22.55, 26.13), (23.14, 26.56)), ((23.14, 26.56), (20.12, 30.86), (18.61, 34.08), (16.85, 37.44)), ((16.85, 37.44), (15.47, 37.89), (12.98, 36.2), (12.98, 34.76)), ((12.98, 34.76), (15.61, 32), (18.19, 29.51), (21.36, 25.27))]),
    ((162, 221, 201),
     [((23.14, 26.56), (23.73, 26.99), (24.33, 27.42), (24.92, 27.86)), ((24.92, 27.86), (22.17, 32.03), (21.81, 35.89), (21, 39.72)), ((21, 39.72), (19.63, 40.17), (16.84, 38.88), (16.85, 37.44)), ((16.85, 37.44), (18.61, 34.08), (20.12, 30.86), (23.14, 26.56))]),
    ((126, 226, 190),
     [((20.48, 20.18), (22.48, 21.63), (24.47, 23.08), (26.47, 24.53)), ((26.47, 24.53), (27.05, 24.95), (27.18, 25.77), (26.76, 26.35)), ((26.76, 26.35), (26.68, 26.46), (26.6, 26.56), (26.52, 26.67)), ((26.52, 26.67), (26.1, 27.25), (25.29, 27.38), (24.71, 26.96)), ((24.71, 26.96), (22.71, 25.51), (20.72, 24.06), (18.72, 22.61)), ((18.72, 22.61), (18.14, 22.19), (18.01, 21.37), (18.43, 20.79)), ((18.43, 20.79), (18.51, 20.69), (18.59, 20.58), (18.67, 20.47)), ((18.67, 20.47), (19.09, 19.89), (19.9, 19.76), (20.48, 20.18))]),
]
TOP, BOTTOM = (46, 164, 128), (10, 84, 68)

def star(x, y, r):
    ends = [(0, -r), (r, 0), (0, r), (-r, 0)]
    for a, b in zip(ends, ends[1:] + ends[:1]):
        near = lambda p, q: (p[0] * .13 + q[0] * .078, p[1] * .13 + q[1] * .078)
        yield from ((x + u, y + v) for u, v in cubic(a, near(a, b), near(b, a), b))

def draw(size):
    n = size * (8 if size < 100 else 4)
    # Small sizes get a larger broom and no glint.
    k, dx, dy = (1.16, -.3, .1) if size <= 24 else (1.08, 0, 0) if size <= 32 else (1, 0, 0)
    def cover(outlines):
        m = Image.new("L", (n, n))
        for o in outlines:
            ImageDraw.Draw(m).polygon([(((x - 22) * k + 22 + dx) * n / 44, ((y - 22) * k + 22 + dy) * n / 44) for x, y in o], fill=255)
        return m
    a = (np.arange(n) + .5) / n
    x, y = np.meshgrid(a, a)
    t = (.25 * x + .75 * y)[..., None]
    im = Image.fromarray((np.array(TOP) * (1 - t) + np.array(BOTTOM) * t).round().astype("uint8"), "RGB")
    shapes = [([p for q in s for p in cubic(*q)], c) for c, s in BROOM]
    shade = Image.new("L", (n, n)); shade.paste(cover(o for o, _ in shapes), (0, round(.9 * n / 44)))
    shade = shade.filter(ImageFilter.GaussianBlur(1.5 * n / 44)).point(lambda v: int(v * .3))
    im.paste((0, 20, 15), (0, 0), shade)
    for o, c in shapes:
        im.paste(c, (0, 0), cover([o]))
    if size > 24:
        im.paste((255, 255, 255), (0, 0), cover([list(star(12.4, 13.2, 4.6))]))
    body = Image.new("L", (n, n)); ImageDraw.Draw(body).polygon(squircle(n - 1, 13 * n / 44), fill=255)
    im.putalpha(body)
    return im.resize((size, size), Image.LANCZOS)

sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
ims = [draw(s) for s in sizes]
ims[-1].save("app.ico", sizes=[(s, s) for s in sizes], append_images=ims[:-1])
ims[-1].save("../docs/icon.png")
