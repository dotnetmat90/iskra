#!/usr/bin/env python3
"""Draws Iskra's wallpaper, a lake at dusk, as SVG (MIT, drawn for Iskra; the same every time):
    dusk.py > dusk.svg && rsvg-convert -w 1920 -h 1080 dusk.svg -o dusk.png
"""
import math, random

R = random.Random(20261201)
W, H, SHORE = 1920, 1080, 716
SUN = (1245, 622)
defs, out = [], []


def mix(a, b, t):
    a, b = [[int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in (a, b)]
    return "#" + "".join(f"{round(x + (y - x) * t):02x}" for x, y in zip(a, b))


def grad(name, y0, y1, *stops):
    s = "".join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>' for o, c, a in stops)
    defs.append(f'<linearGradient id="{name}" gradientUnits="userSpaceOnUse" x1="0" y1="{y0}" x2="0" y2="{y1}">{s}</linearGradient>')
    return f"url(#{name})"


def poly(points, fill, extra=""):
    return f'<path d="M{" L".join(f"{x:.1f} {y:.1f}" for x, y in points)}Z" fill="{fill}" {extra}/>'


def rough(name, freq, scale, seed):
    defs.append(f'<filter id="{name}" x="-5%" y="-5%" width="110%" height="110%"><feTurbulence type="fractalNoise" '
                f'baseFrequency="{freq}" numOctaves="4" seed="{seed}"/><feDisplacementMap in="SourceGraphic" '
                f'scale="{scale}" xChannelSelector="R" yChannelSelector="G"/></filter>')
    return f'filter="url(#{name})"'


def ridge(y, amp, rough_, steps=8, peaks=None):
    """A ridge line by midpoint displacement; `peaks` are fixed points (x, y)."""
    pts = peaks or [(-40, y + R.uniform(-amp, amp) * .4), (W + 40, y + R.uniform(-amp, amp) * .4)]
    for _ in range(steps):
        new = []
        for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
            new += [(x0, y0), ((x0 + x1) / 2, (y0 + y1) / 2 + R.uniform(-1, 1) * amp)]
        pts = new + [pts[-1]]
        amp *= rough_
        if len(pts) > 700:
            break
    return pts


# Sky, stars, sun.
sky = [(0, "#10164a", 1), (.2, "#25307f", 1), (.42, "#5b48a8", 1), (.6, "#a657b3", 1), (.76, "#ee7fa9", 1),
       (.89, "#ffae94", 1), (1, "#ffd9a6", 1)]
out.append(f'<rect width="{W}" height="{SHORE}" fill="{grad("sky", 0, SHORE, *sky)}"/>')
for _ in range(230):
    x, y = R.uniform(0, W), R.uniform(0, 1) ** 1.7 * 360
    out.append(f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{R.choice([.6, .7, .9, 1.3]):.1f}" fill="#fff" '
               f'opacity="{(1 - y / 390) * R.uniform(.3, 1):.2f}"/>')
defs.append(f'<radialGradient id="glow" gradientUnits="userSpaceOnUse" cx="{SUN[0]}" cy="{SUN[1]}" r="620">'
            '<stop offset="0" stop-color="#fff0c4" stop-opacity=".95"/><stop offset=".16" stop-color="#ffd09a" stop-opacity=".6"/>'
            '<stop offset=".5" stop-color="#ff8fae" stop-opacity=".22"/><stop offset="1" stop-color="#ff8fae" stop-opacity="0"/></radialGradient>')
out.append(f'<rect width="{W}" height="{SHORE}" fill="url(#glow)"/>')
out.append(f'<circle cx="{SUN[0]}" cy="{SUN[1]}" r="74" fill="{grad("sun", 545, 700, (0, "#fffbe6", 1), (1, "#ffc98d", 1))}"/>')


def cloud(cx, base, w, h, n, dark, body, light, idx):
    """Puffs that are highest in the middle: a dark layer, the body and lit tops nearer the sun."""
    side = 1 if SUN[0] > cx else -1
    puffs = []
    for i in range(n):
        t = (i + R.uniform(.1, .9)) / n * 2 - 1
        top = (1 - abs(t) ** 1.6) * h
        r = R.uniform(.16, .30) * h * (1.15 - abs(t) * .6)
        puffs.append((cx + t * w / 2, base - R.uniform(.05, 1) * max(top - r, 0) - r * .35, r))
    puffs.sort(key=lambda p: p[1])
    f1 = grad(f"c{idx}a", base - h, base, (0, dark, 1), (1, mix(dark, light, .45), .85))
    f2 = grad(f"c{idx}b", base - h, base, (0, body, 1), (.75, mix(body, light, .5), .95), (1, light, .3))
    g = [f'<g {rough(f"cr{idx}", .018, 26, idx + 3)}>']
    for fill, dx, dy, k in ((f1, -side * 9, 4, 1.06), (f2, 0, 0, 1)):
        g += [f'<circle cx="{x + dx:.1f}" cy="{y + dy:.1f}" r="{r * k:.1f}" fill="{fill}"/>' for x, y, r in puffs]
    # Soft light on the side of the sun, and a few crisp edges.
    defs.append(f'<filter id="cb{idx}" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="{h * .035:.1f}"/></filter>')
    g.append(f'<g filter="url(#cb{idx})">')
    for x, y, r in puffs:
        g.append(f'<circle cx="{x + side * r * .4:.1f}" cy="{y - r * .25:.1f}" r="{r * .62:.1f}" fill="{light}" opacity=".5"/>')
        g.append(f'<circle cx="{x - side * r * .5:.1f}" cy="{y + r * .5:.1f}" r="{r * .5:.1f}" fill="{dark}" opacity=".22"/>')
    g.append("</g>")
    for x, y, r in puffs[::2]:
        a0, a1 = (-1.9, -.5) if side > 0 else (-2.6, -1.2)
        p0, p1 = [(x + r * .93 * math.cos(a), y + r * .93 * math.sin(a)) for a in (a0, a1)]
        g.append(f'<path d="M{p0[0]:.1f} {p0[1]:.1f}A{r * .93:.1f} {r * .93:.1f} 0 0 1 {p1[0]:.1f} {p1[1]:.1f}A{r * 1.15:.1f} {r * 1.15:.1f} 0 0 0 {p0[0]:.1f} {p0[1]:.1f}Z" fill="#fff0da" opacity=".38"/>')
    g.append("</g>")
    out.extend(g)


def streak(x, y, w, h, fill, a):
    d = f"M{x - w / 2} {y} C{x - w / 5} {y - h} {x + w / 4} {y - h * 1.2} {x + w / 2} {y - h * .3} C{x + w / 5} {y - h * .1} {x - w / 5} {y + h * .3} {x - w / 2} {y}Z"
    out.append(f'<path d="{d}" fill="{fill}" opacity="{a}"/>')


out.append(f'<g {rough("wisp", .012, 34, 5)}>')
for _ in range(26):
    y = R.uniform(120, 590)
    c = mix("#7f6ad0", "#ffc1a8", min(1, max(0, (y - 120) / 440)))
    streak(R.uniform(0, W), y, R.uniform(160, 620), R.uniform(4, 15), c, round(R.uniform(.16, .5), 2))
out.append("</g>")
cloud(1640, 520, 660, 330, 46, "#6246a3", "#a967bb", "#ffb3a6", 1)
cloud(1890, 590, 520, 220, 30, "#8a50ab", "#d477b2", "#ffc6a4", 2)
cloud(905, 585, 460, 135, 30, "#9958b2", "#e589b4", "#ffd3ae", 3)
cloud(130, 500, 520, 200, 34, "#4d3f9d", "#8358b4", "#ee93b4", 4)
cloud(430, 600, 400, 90, 22, "#8251ae", "#c770b5", "#ffb5a8", 5)


def range_(pts, top, low, idx, lit=None, shade=None):
    """Mountains, with facets that are lit on the side of the sun."""
    ymin = min(y for _, y in pts)
    body = pts + [(W + 40, SHORE), (-40, SHORE)]
    defs.append(f'<clipPath id="m{idx}">{poly(body, "#000")}</clipPath>')
    out.append(poly(body, grad(f"mg{idx}", ymin, SHORE, (0, top, 1), (1, low, 1))))
    if not lit:
        return
    out.append(f'<g clip-path="url(#m{idx})"><g {rough(f"mr{idx}", .03, 14, idx + 40)}>')
    step = 5
    for i in range(0, len(pts) - step, step):
        (x0, y0), (x1, y1) = pts[i], pts[i + step]
        depth = (SHORE - min(y0, y1)) * R.uniform(.25, .75)
        toward = (y1 > y0) == (SUN[0] > x0)
        lean = R.uniform(10, 46) * (1 if y1 > y0 else -1)
        f = lit if toward else shade
        fade = grad(f"f{idx}_{i}", min(y0, y1), min(y0, y1) + depth, (0, f, .85 if toward else .6), (1, f, 0))
        out.append(poly([(x0 - 1, y0 - 4), (x1 + 1, y1 - 4), (x1 + lean, y1 + depth * .7), ((x0 + x1) / 2 + lean * 1.3, y0 + depth)], fade))
    out.append("</g></g>")


range_(ridge(600, 42, .56), "#b673bd", "#ffc0a6", 1)
range_(ridge(0, 34, .55, 6, [(-40, 560), (110, 470), (235, 545), (400, 392), (520, 500), (640, 452), (790, 600), (960, 655), (1200, 690),
                            (1420, 640), (1560, 540), (1690, 590), (1800, 490), (1960, 570)]),
       "#574a9f", "#e08ab4", 2, "#ffab9f", "#3a3684")
range_(ridge(0, 18, .56, 6, [(-40, 628), (200, 600), (420, 655), (640, 640), (880, 694), (1180, 712), (1500, 690), (1700, 632), (1960, 600)]),
       "#443e90", "#8c5fae", 3, "#b66eae", "#312d73")


def city(x0, x1, hmax, color, base_color, lights, idx, density):
    x = x0
    fill = grad(f"b{idx}", SHORE - hmax, SHORE, (0, color, 1), (1, base_color, 1))
    while x < x1:
        w = R.choice([14, 18, 22, 26, 32, 38])
        mid = 1 - abs((x - x0) / (x1 - x0) * 2 - 1) ** 1.5
        h = hmax * (.14 + .86 * mid * R.uniform(.25, 1))
        y = SHORE - h
        out.append(f'<rect x="{x}" y="{y:.1f}" width="{w}" height="{h:.1f}" fill="{fill}"/>')
        kind = R.random()
        if h > hmax * .5 and kind < .6:  # set back top and a mast
            out.append(f'<rect x="{x + w * .2:.1f}" y="{y - h * .1:.1f}" width="{w * .6:.1f}" height="{h * .1 + 1:.1f}" fill="{fill}"/>')
            out.append(f'<rect x="{x + w / 2 - .8:.1f}" y="{y - h * .26:.1f}" width="1.6" height="{h * .17:.1f}" fill="{color}"/>')
            out.append(f'<circle cx="{x + w / 2:.1f}" cy="{y - h * .26:.1f}" r="1.8" fill="#ff6f7d"/>')
        elif kind < .68:
            out.append(poly([(x, y + 1), (x + w, y + 1), (x + w, y - w * .4)], fill))
        # The edge that faces the sun.
        out.append(f'<rect x="{x + w - 2.5}" y="{y:.1f}" width="2.5" height="{h:.1f}" fill="#ffb59f" opacity=".5"/>')
        wy = y + 5
        while wy < SHORE - 6:
            wx = x + 3
            while wx < x + w - 5:
                if R.random() < density:
                    out.append(f'<rect x="{wx:.1f}" y="{wy:.1f}" width="2.4" height="3" fill="{R.choice(lights)}" opacity="{R.uniform(.5, 1):.2f}"/>')
                wx += 4.6
            wy += 6
        x += w + R.choice([-3, 0, 1, 3])


warm = ["#ffe2a0", "#ffd27d", "#fff3cf", "#ffb98a"]
city(470, 1120, 150, "#8a5cb0", "#e58fb4", warm, 1, .12)
city(400, 1060, 232, "#4b3f95", "#80559f", warm + ["#a9e4ff"], 2, .36)
city(330, 1180, 72, "#2f2c70", "#46377f", warm, 3, .4)
# Trees along the far shore.
shore = [(x, SHORE - R.uniform(3, 13) - 7 * math.sin(x / 90) ** 2) for x in range(-10, W + 20, 5)]
out.append(poly(shore + [(W + 10, SHORE + 2), (-10, SHORE + 2)], "#2b2766"))

# The lake: the scene upside down, rippled and darkened, with glints.
scene = "\n".join(out)
out = []
defs.append('<filter id="water" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency=".006 .11" '
            'numOctaves="3" seed="9"/><feDisplacementMap in="SourceGraphic" scale="34" xChannelSelector="R" yChannelSelector="B"/></filter>')
defs.append(f'<clipPath id="lake"><rect y="{SHORE}" width="{W}" height="{H - SHORE}"/></clipPath>')
out.append(f'<g clip-path="url(#lake)"><rect y="{SHORE}" width="{W}" height="{H - SHORE}" fill="#4a3f98"/>'
           f'<g filter="url(#water)"><use href="#scene" transform="translate(0 {SHORE * 1.9:.1f}) scale(1 -.9)"/></g>'
           f'<rect y="{SHORE}" width="{W}" height="{H - SHORE}" fill="{grad("deep", SHORE, H, (0, "#2d2a78", .12), (.45, "#1f2270", .5), (1, "#0d1245", .92))}"/>')
for _ in range(430):
    t = R.random() ** 1.5
    y = SHORE + 3 + t * 300
    near = R.random() < .6
    x = R.gauss(SUN[0], 26 + t * 120) if near else R.uniform(0, W)
    w = R.uniform(8, 34) * (1 + t * 2)
    c = R.choice(["#fff0c9", "#ffd7a3", "#ffb6a0"]) if near else R.choice(["#f29bc0", "#a98be0", "#ffc3ae"])
    out.append(f'<ellipse cx="{x:.1f}" cy="{y:.1f}" rx="{w:.1f}" ry="{.7 + t * 1.3:.2f}" fill="{c}" opacity="{(.75 if near else .3) * (1 - t * .6) * R.uniform(.4, 1):.2f}"/>')
out.append("</g>")
defs.append('<linearGradient id="mist" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffc4b0" stop-opacity="0"/>'
            '<stop offset=".5" stop-color="#ffc4b0" stop-opacity=".42"/><stop offset="1" stop-color="#ffc4b0" stop-opacity="0"/></linearGradient>')
out.append(f'<rect y="{SHORE - 46}" width="{W}" height="84" fill="url(#mist)"/>')


def pine(x, base, h, color, rim):
    """A pine: a trunk and ragged layers of branches; the side of the sun has a thin light edge."""
    left, right = [], []
    n = max(7, int(h / 13))
    for i in range(n):
        t = (i + 1) / n
        y, spread = base - h + h * .93 * t, h * .21 * t ** .85
        for pts, s in ((left, -1), (right, 1)):
            reach = spread * R.uniform(.72, 1.12)
            pts += [(x + s * reach, y + R.uniform(0, h * .02)), (x + s * reach * .5, y - h * .012), (x + s * reach * .36, y - h * .002)]
    g = f'<rect x="{x - h * .012:.1f}" y="{base - h * .12:.1f}" width="{h * .024:.1f}" height="{h * .16:.1f}" fill="{color}"/>'
    g += poly([(x, base - h)] + right + left[::-1], color)
    side = right if SUN[0] > x else left
    line = " L".join(f"{a:.1f} {b:.1f}" for a, b in [(x, base - h)] + side[: len(side) * 2 // 3])
    return g + f'<path d="M{line}" fill="none" stroke="{rim}" stroke-width="1" opacity=".45"/>'


def hill(points, color, low, idx):
    pts = ridge(0, 7, .6, 5, points)
    out.append(poly(pts + [(points[-1][0], H + 20), (points[0][0], H + 20)], grad(f"h{idx}", min(p[1] for p in pts), H, (0, color, 1), (1, low, 1))))
    return pts


def on(pts, x):
    for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
        if x0 <= x <= x1:
            return y0 + (y1 - y0) * (x - x0) / max(x1 - x0, .01)
    return H


far = hill([(-40, 800), (150, 812), (330, 862), (520, 915), (700, 985), (900, 1075), (960, 1110)], "#2a2670", "#1a1c58", 1)
for x in sorted(R.uniform(-10, 560) for _ in range(44)):
    out.append(pine(x, on(far, x) + 5, R.uniform(50, 120), "#25235f", "#c678b4"))
right = hill([(1120, 1110), (1200, 1070), (1330, 990), (1450, 925), (1600, 868), (1760, 838), (1960, 800)], "#231f61", "#131647", 2)
for x in sorted([R.uniform(1500, 1640) for _ in range(9)] + [R.uniform(1770, 1930) for _ in range(19)]):
    out.append(pine(x, on(right, x) + 6, R.uniform(80, 190), "#1b1a52", "#e58bae"))
# A cabin with its lights on.
cx, cy = 1700, on(right, 1700) + 6
defs.append(f'<radialGradient id="lamp" gradientUnits="userSpaceOnUse" cx="{cx}" cy="{cy - 14:.1f}" r="75"><stop offset="0" stop-color="#ffc56e" stop-opacity=".42"/><stop offset=".5" stop-color="#ffc56e" stop-opacity=".1"/><stop offset="1" stop-color="#ffc56e" stop-opacity="0"/></radialGradient>')
out.append(f'<rect x="{cx - 27}" y="{cy - 30:.1f}" width="54" height="34" fill="#2a2058"/>')
out.append(poly([(cx - 36, cy - 27), (cx, cy - 58), (cx + 36, cy - 27)], "#171544"))
out.append(f'<path d="M{cx - 36} {cy - 27:.1f}L{cx} {cy - 58:.1f}" stroke="#f295a8" stroke-width="1.6" opacity=".8"/>')
out.append(f'<rect x="{cx + 13}" y="{cy - 62:.1f}" width="7" height="22" fill="#171544"/>')
for wx in (cx - 19, cx + 6):
    out.append(f'<rect x="{wx}" y="{cy - 22:.1f}" width="13" height="12" fill="#ffd47e"/><path d="M{wx + 6.5} {cy - 22:.1f}v12M{wx} {cy - 16:.1f}h13" stroke="#5c3a4e"/>')
out.append(f'<circle cx="{cx}" cy="{cy - 14:.1f}" r="75" fill="url(#lamp)"/>')
near = hill([(-40, 905), (170, 930), (420, 1000), (760, 1040), (1100, 1050), (1500, 1012), (1960, 930)], "#15154a", "#090b2c", 3)
for x in sorted([R.uniform(-20, 300) for _ in range(15)] + [R.uniform(1740, 1940) for _ in range(6)]):
    out.append(pine(x, on(near, x) + 8, R.uniform(130, 300) * (1 - min(x, W - x) / 800), "#0e1038", "#b86aac"))
blades = []
for _ in range(900):
    x = R.uniform(0, W)
    y, h, lean = on(near, x) + 3, R.uniform(5, 20), R.uniform(-7, 7)
    blades.append(f"M{x:.1f} {y:.1f}q{lean * .2:.1f} {-h * .6:.1f} {lean:.1f} {-h:.1f}")
out.append(f'<path d="{"".join(blades)}" fill="none" stroke="#12133f" stroke-width="1.5"/>')
for x, y, s in [(820, 300, 10), (850, 284, 8), (884, 297, 9), (800, 270, 6), (918, 276, 6)]:
    out.append(f'<path d="M{x - s} {y - s * .4:.1f}q{s * .6:.1f} {-s * .3:.1f} {s} {s * .4:.1f}q{s * .4:.1f} {-s * .7:.1f} {s} {-s * .4:.1f}" fill="none" stroke="#2a2766" stroke-width="1.8" stroke-linecap="round"/>')
# Fine grain, so the gradients do not show bands.
defs.append('<filter id="grain" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency=".9" numOctaves="2" seed="2"/>'
            '<feColorMatrix values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  .5 0 0 0 -.2"/></filter>')
out.append(f'<rect width="{W}" height="{H}" filter="url(#grain)" opacity=".13"/>')
print(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}"><defs>{"".join(defs)}<g id="scene">{scene}</g></defs>'
      f'<use href="#scene"/>{"".join(out)}</svg>')
