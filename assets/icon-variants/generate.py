#!/usr/bin/env python3
"""Generates Renom icon variants (no paper) as standalone SVGs."""
import math, random, os, sys

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)

YEL, ORG, RED = '#FFD23A', '#FF7A1F', '#FF3B30'
CREAM = '#FFF6E8'


def f1(v):
    return f'{v:.1f}'


# ---------------------------------------------------------------- the R
class Layer:
    def __init__(self, k, cx, cy, s, rot):
        d = 17 * k
        x, top, r = 201 - d, 205 - d, 46.7 + d
        ccx, ccy = 257.9, 251.7
        main = [(x, 424), (x, top), (ccx, top)]
        self.i_stem_top = 1
        n = 24
        for i in range(n + 1):
            a = -math.pi / 2 + math.pi * i / n
            main.append((ccx + r * math.cos(a), ccy + r * math.sin(a)))
            if i == n // 2:
                self.i_bowl = len(main) - 1
        main.append((201, ccy + r))
        leg = [(243.2 + 20.7 * k, 332.4), (306.9 + 20.7 * k, 424)]
        ca, sa = math.cos(math.radians(rot)), math.sin(math.radians(rot))

        def T(p):
            px, py = p[0] - 258, p[1] - 297.5
            return (cx + s * (px * ca - py * sa), cy + s * (px * sa + py * ca))

        self.subs, c = [], 0.0
        self.marks = {}
        for si, sub in enumerate((main, leg)):
            pts, prev = [], None
            for i, p in enumerate(sub):
                q = T(p)
                if prev is not None:
                    c += math.dist(prev, q)
                pts.append((q[0], q[1], c))
                prev = q
            self.subs.append(pts)
            if si == 0:
                self.marks['stem_top'] = pts[self.i_stem_top][2]
                self.marks['bowl'] = pts[self.i_bowl][2]
                self.marks['main_end'] = pts[-1][2]
        self.total = c

    def f(self, name):
        return self.marks[name] / self.total

    def at(self, f):
        t = f * self.total
        for sub in self.subs:
            for a, b in zip(sub, sub[1:]):
                if a[2] <= t <= b[2]:
                    u = (t - a[2]) / max(b[2] - a[2], 1e-9)
                    return (a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u)
        return self.subs[-1][-1][:2]

    def partial(self, f):
        t = f * self.total
        out = []
        for sub in self.subs:
            pts = []
            for a, b in zip(sub, sub[1:]):
                if a[2] > t:
                    break
                if not pts:
                    pts.append(a[:2])
                if b[2] <= t:
                    pts.append(b[:2])
                else:
                    u = (t - a[2]) / max(b[2] - a[2], 1e-9)
                    pts.append((a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u))
                    break
            if len(pts) > 1:
                out.append(pts)
        return out


def dpath(pts):
    return 'M' + 'L'.join(f'{f1(x)} {f1(y)}' for x, y in pts)


def stroke(pts, col, w, op=None, extra=''):
    o = f' stroke-opacity="{op}"' if op is not None else ''
    return (f'<path d="{dpath(pts)}" fill="none" stroke="{col}" stroke-width="{w}" '
            f'stroke-linecap="round" stroke-linejoin="round"{o}{extra}/>')


class R:
    """The three-line R. lit = (yellow, orange, red) fraction drawn."""

    def __init__(self, cx=258, cy=298, s=1.0, rot=0):
        self.s = s
        self.L = [Layer(k, cx, cy, s, rot) for k in range(3)]  # 0 yel, 1 org, 2 red
        self.cols = [YEL, ORG, RED]

    def draw(self, lit=(1, 1, 1), sw=9, ghost=0.22, grad=None, core=True, glow=True):
        w = sw * self.s
        o = []
        if ghost:
            for L, c in zip(self.L, self.cols):
                for sub in L.partial(1.0):
                    o.append(stroke(sub, c, w * 0.6, ghost))
        order = [0, 1, 2]
        g = []
        for i in order:
            if lit[i] <= 0:
                continue
            for sub in self.L[i].partial(lit[i]):
                g.append(stroke(sub, grad or self.cols[i], w))
        if glow:
            o.append(f'<g filter="url(#glow)" opacity="0.85">{"".join(g)}</g>')
        o.extend(g)
        if core:
            for i in order:
                for sub in self.L[i].partial(lit[i]):
                    o.append(stroke(sub, CREAM, max(1.2, w * 0.2), 0.45))
        return ''.join(o)


# ---------------------------------------------------------------- beams, sparks
def beam(p, q, col=RED, w=3.5, core=True, glow=True):
    (x1, y1), (x2, y2) = p, q
    o = []
    if glow:
        o.append(f'<g filter="url(#glow)" opacity="0.75">{stroke([p, q], col, w * 3)}</g>')
    o.append(stroke([p, q], col, w))
    if core:
        o.append(stroke([p, q], CREAM, w * 0.34))
    return ''.join(o)


def spark(p, col=YEL, seed=1, n=7, rays=(12, 28), halo=17, core=7, embers=4, aim=None, spread=300, ring=False):
    rng = random.Random(seed)
    x, y = p
    o = [f'<g filter="url(#glow)"><circle cx="{f1(x)}" cy="{f1(y)}" r="{halo}" fill="{col}"/></g>']
    if ring:
        for rr, op in ((26, .5), (38, .3), (52, .16)):
            o.append(f'<circle cx="{f1(x)}" cy="{f1(y)}" r="{rr}" fill="none" stroke="{col}" stroke-width="1.8" stroke-opacity="{op}"/>')
    for i in range(n):
        if aim is None:
            a = 2 * math.pi * i / n + rng.uniform(-.2, .2)
        else:
            a = math.radians(aim - spread / 2 + spread * (i + .5) / n + rng.uniform(-6, 6))
        r0, r1 = 11, 11 + rng.uniform(*rays)
        o.append(stroke([(x + r0 * math.cos(a), y + r0 * math.sin(a)), (x + r1 * math.cos(a), y + r1 * math.sin(a))], col, 3))
        if i < embers:
            r2 = r1 + rng.uniform(8, 24)
            o.append(f'<circle cx="{f1(x + r2 * math.cos(a))}" cy="{f1(y + r2 * math.sin(a))}" r="{f1(rng.uniform(1.2, 2.6))}" fill="{col}"/>')
    o.append(f'<circle cx="{f1(x)}" cy="{f1(y)}" r="{core}" fill="#FFF"/>')
    return ''.join(o)


def flare(p, col=RED, size=1.0):
    x, y = p
    o = [f'<g filter="url(#glow)"><circle cx="{f1(x)}" cy="{f1(y)}" r="{f1(24 * size)}" fill="{col}"/></g>']
    for a in (0, 90, 45, 135):
        L = (70 if a in (0, 90) else 38) * size
        dx, dy = L * math.cos(math.radians(a)), L * math.sin(math.radians(a))
        o.append(stroke([(x - dx, y - dy), (x + dx, y + dy)], CREAM, 1.6, .7))
    o.append(f'<circle cx="{f1(x)}" cy="{f1(y)}" r="{f1(8 * size)}" fill="#FFF"/>')
    return ''.join(o)


# ---------------------------------------------------------------- laser heads (nozzle tip at origin, body toward -y)
def head(p, toward=None, angle=None, style='box', sc=1.0, led=(RED, ORG, YEL), lens=RED):
    x, y = p
    a = angle if angle is not None else math.degrees(math.atan2(toward[1] - y, toward[0] - x)) - 90
    g = [f'<g transform="translate({f1(x)} {f1(y)}) rotate({f1(a)}) scale({sc})">']
    if style == 'box':
        g.append('<path d="M-34 -16H34L14 -2Q0 3 -14 -2Z" fill="#2E2628"/>')
        g.append('<rect x="-12" y="-8" width="24" height="5" rx="2" fill="#120D0E"/>')
        g.append('<rect x="-60" y="-64" width="120" height="50" rx="14" fill="url(#hb)" stroke="#8A7B7D" stroke-width="1.2"/>')
        g.append('<rect x="-60" y="-64" width="120" height="10" rx="5" fill="#8A7E80" opacity=".8"/>')
        for fx in (-50, -43, 43, 50):
            g.append(f'<rect x="{fx - 1.5}" y="-46" width="3" height="26" rx="1.5" fill="#241C1E"/>')
        for i, c in enumerate(led):
            g.append(f'<circle cx="{-24 + 24 * i}" cy="-35" r="6" fill="{c}"/><circle cx="{-24 + 24 * i - 1.5}" cy="-36.5" r="2" fill="#fff" opacity=".7"/>')
    elif style == 'turret':
        g.append('<path d="M-16 -24H16L7 0H-7Z" fill="#2E2628"/>')
        g.append('<circle cx="0" cy="-58" r="40" fill="url(#hb)" stroke="#8A7B7D" stroke-width="1.5"/>')
        g.append('<circle cx="0" cy="-58" r="30" fill="#161012" stroke="#5A4E50" stroke-width="3"/>')
        for i in range(12):
            t = math.radians(i * 30)
            g.append(stroke([(34 * math.cos(t), -58 + 34 * math.sin(t)), (38 * math.cos(t), -58 + 38 * math.sin(t))], '#2E2628', 2))
        g.append(f'<circle cx="0" cy="-58" r="18" fill="url(#lens)"/>')
        g.append('<circle cx="-6" cy="-64" r="5" fill="#fff" opacity=".65"/>')
    elif style == 'slim':
        g.append('<path d="M-13 -10H13L5 0H-5Z" fill="#2E2628"/>')
        g.append('<rect x="-19" y="-104" width="38" height="96" rx="11" fill="url(#hbh)" stroke="#8A7B7D" stroke-width="1.2"/>')
        for by in (-86, -68, -50):
            g.append(f'<rect x="-19" y="{by}" width="38" height="5" fill="#241C1E"/>')
        g.append('<rect x="-14" y="-98" width="5" height="84" rx="2.5" fill="#fff" opacity=".14"/>')
        g.append(f'<circle cx="0" cy="-30" r="5" fill="{led[0]}"/><circle cx="0" cy="-17" r="3" fill="{led[1]}"/>')
    elif style == 'gatling':   # three barrels, nozzles 17 apart (for the three stems)
        g.append('<rect x="-33" y="-12" width="66" height="8" rx="3" fill="#2E2628"/>')
        for bx in (-17, 0, 17):
            g.append(f'<path d="M{bx - 6} -14H{bx + 6}L{bx + 2.5} 0H{bx - 2.5}Z" fill="#2E2628"/>')
        g.append('<rect x="-46" y="-70" width="92" height="60" rx="14" fill="url(#hb)" stroke="#8A7B7D" stroke-width="1.2"/>')
        g.append('<rect x="-46" y="-70" width="92" height="10" rx="5" fill="#8A7E80" opacity=".8"/>')
        for i, c in enumerate((RED, ORG, YEL)):
            g.append(f'<circle cx="{-17 + 17 * i}" cy="-38" r="5.5" fill="{c}"/><circle cx="{-17 + 17 * i - 1.4}" cy="-39.4" r="1.8" fill="#fff" opacity=".7"/>')
        g.append('<rect x="-30" y="-26" width="60" height="3" rx="1.5" fill="#241C1E"/>')
    g.append('</g>')
    nozzle = f'<g filter="url(#glow)"><circle cx="{f1(x)}" cy="{f1(y)}" r="9" fill="{lens}"/></g><circle cx="{f1(x)}" cy="{f1(y)}" r="3.5" fill="#fff"/>'
    return ''.join(g) + nozzle


# ---------------------------------------------------------------- frame
def svg(body, bg='black', name='icon', extra_defs=''):
    bgs = {
        'black': '<rect width="512" height="512" fill="url(#bg)"/>',
        'warm': '<rect width="512" height="512" fill="url(#bg)"/><rect width="512" height="512" fill="url(#warm)"/>',
        'grid': '<rect width="512" height="512" fill="url(#bg)"/>' + ''.join(
            f'<path d="M{i} 0V512M0 {i}H512" stroke="#FFF" stroke-opacity=".045" stroke-width="1.5"/>' for i in range(32, 512, 32)),
        'spot': '<rect width="512" height="512" fill="url(#bg)"/><rect width="512" height="512" fill="url(#spot)"/>',
    }[bg]
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 512 512" role="img" aria-label="Renom app icon ({name})"><defs>
<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0B0606"/><stop offset="1" stop-color="#000"/></linearGradient>
<radialGradient id="warm" cx=".5" cy=".62" r=".6"><stop offset="0" stop-color="#FF3B30" stop-opacity=".22"/><stop offset="1" stop-color="#FF3B30" stop-opacity="0"/></radialGradient>
<radialGradient id="spot" cx=".5" cy=".55" r=".55"><stop offset="0" stop-color="#FFB060" stop-opacity=".12"/><stop offset="1" stop-color="#FFB060" stop-opacity="0"/></radialGradient>
<linearGradient id="hb" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#6B5F61"/><stop offset="1" stop-color="#2F2628"/></linearGradient>
<linearGradient id="hbh" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#3A3032"/><stop offset=".4" stop-color="#7A6E70"/><stop offset="1" stop-color="#2A2123"/></linearGradient>
<radialGradient id="lens" cx=".4" cy=".35" r=".8"><stop offset="0" stop-color="#FFB09A"/><stop offset=".45" stop-color="#FF3B30"/><stop offset="1" stop-color="#3A0F0C"/></radialGradient>
<filter id="glow" filterUnits="userSpaceOnUse" x="-120" y="-120" width="752" height="752"><feGaussianBlur stdDeviation="9"/></filter>
<filter id="soft" filterUnits="userSpaceOnUse" x="-120" y="-120" width="752" height="752"><feGaussianBlur stdDeviation="22"/></filter>
<clipPath id="c"><rect width="512" height="512" rx="114"/></clipPath>{extra_defs}
</defs><g clip-path="url(#c)">{bgs}{body}</g><rect x="1.5" y="1.5" width="509" height="509" rx="112.5" fill="none" stroke="#FFF" stroke-opacity=".13" stroke-width="3"/></svg>'''


V = []


def variant(name):
    def deco(fn):
        V.append((name, fn))
        return fn
    return deco


# 01 -- the old layout without the paper
@variant('fan-overhead')
def _():
    r = R(258, 302, 1.05)
    fr = (.94, .62, r.L[2].f('stem_top'))
    t = [r.L[i].at(fr[i]) for i in range(3)]
    n = (256, 76)
    b = r.draw(fr)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += beam(n, t[i], c)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += spark(t[i], c, seed=i + 3)
    b += head(n, angle=0, style='box')
    return svg(b, 'black')


# 02 -- 45 degrees from the top-left corner, drawing along the bowl
@variant('corner-tl-45')
def _():
    r = R(262, 304, 1.05)
    fr = .62
    t = r.L[1].at(fr)
    n = (92, 92)
    b = r.draw((fr, fr, fr))
    b += beam(n, t, RED, 4)
    b += spark(t, ORG, seed=7, aim=215, spread=200, n=8, halo=20, core=8)
    b += head(n, toward=t, style='box', sc=1.1)
    return svg(b, 'black')


# 03 -- from the top-right, shallow, landing on the stem corner
@variant('shallow-from-right')
def _():
    r = R(250, 306, 1.1)
    fr = r.L[2].f('stem_top')
    t = r.L[2].at(fr)
    n = (418, 84)
    b = r.draw((fr, fr, fr), ghost=.3)
    b += beam(n, t, RED, 4)
    b += spark(t, RED, seed=2, aim=330, spread=220, n=8, halo=20)
    b += head(n, toward=t, style='box', sc=1.0)
    return svg(b, 'black')


# 04 -- from the left, horizontal, striking the stem
@variant('horizontal-left')
def _():
    r = R(274, 300, 1.08)
    fr = .12
    t = r.L[2].at(fr)
    n = (74, t[1])
    b = r.draw((fr + .02, fr + .02, fr), ghost=.3)
    b += beam(n, t, RED, 4)
    b += spark(t, RED, seed=4, aim=0, spread=200, n=8, halo=20)
    b += head(n, toward=t, style='box', sc=1.1)
    return svg(b, 'warm')


# 05 -- gatling head, three parallel vertical beams onto the three stems
@variant('gatling-parallel')
def _():
    r = R(270, 310, 1.12)
    fr = r.L[0].f('stem_top')
    t = [r.L[i].at(r.L[i].f('stem_top')) for i in range(3)]
    n = [(t[2][0] + 0, 78), (t[1][0], 78), (t[0][0], 78)]
    cx = t[1][0]
    b = r.draw([r.L[i].f('stem_top') for i in range(3)], ghost=.3)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += beam((t[i][0], 78), t[i], c, 3)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += spark(t[i], c, seed=i + 9, aim=270 if False else None, n=6, halo=14, core=5, rays=(8, 18), embers=2)
    b += head((cx, 78), angle=0, style='gatling', sc=1.0)
    return svg(b, 'black')


# 06 -- from the bottom, pointing up
@variant('from-below')
def _():
    r = R(258, 262, 1.0)
    fr = r.L[2].f('bowl')
    t = r.L[1].at(fr)
    n = (330, 478)
    b = r.draw((fr, fr, fr), ghost=.3)
    b += beam(n, t, ORG, 4)
    b += spark(t, ORG, seed=5, aim=120, spread=200, n=8, halo=20)
    b += head(n, toward=t, style='box', sc=1.0)
    return svg(b, 'black')


# 07 -- one big beam to the leg, ember shower, bigger R
@variant('big-focus-leg')
def _():
    r = R(250, 300, 1.2)
    t = r.L[1].at(.96)
    n = (332, 60)
    b = r.draw((1, 1, 1))
    b += beam(n, t, YEL, 6)
    b += spark(t, YEL, seed=8, aim=270, spread=220, n=10, rays=(14, 36), halo=24, core=9, embers=8)
    b += head(n, toward=t, style='slim', sc=1.0, lens=YEL, led=(YEL, ORG, RED))
    return svg(b, 'warm')


# 08 -- gantry rail across the top
@variant('gantry-rail')
def _():
    r = R(258, 306, 1.05)
    fr = r.L[1].f('bowl')
    t = r.L[1].at(fr)
    x = t[0]
    rail = ('<rect x="30" y="40" width="452" height="16" rx="8" fill="url(#hb)" stroke="#8A7B7D" stroke-width="1.2"/>'
            '<rect x="30" y="40" width="452" height="4" rx="2" fill="#9A8E90" opacity=".7"/>'
            + ''.join(f'<circle cx="{c}" cy="48" r="2.5" fill="#241C1E"/>' for c in (60, 452))
            + f'<rect x="{x - 34}" y="30" width="68" height="36" rx="8" fill="url(#hbh)" stroke="#8A7B7D" stroke-width="1.2"/>'
            + f'<circle cx="{x - 18}" cy="48" r="4" fill="{RED}"/><circle cx="{x}" cy="48" r="4" fill="{ORG}"/><circle cx="{x + 18}" cy="48" r="4" fill="{YEL}"/>')
    n = (x, 80)
    b = r.draw((fr, fr, fr), ghost=.3) + rail
    b += f'<path d="M{x - 10} 66H{x + 10}L{x + 4} 80H{x - 4}Z" fill="#2E2628"/>'
    b += beam(n, t, RED, 4)
    b += spark(t, ORG, seed=11, aim=270, spread=220, n=8, halo=18)
    b += f'<g filter="url(#glow)"><circle cx="{x}" cy="80" r="8" fill="{RED}"/></g><circle cx="{x}" cy="80" r="3.5" fill="#fff"/>'
    return svg(b, 'grid')


# 09 -- two lasers crossing into the notch
@variant('crossfire-V')
def _():
    r = R(258, 304, 1.05)
    t = (252, 336)
    n1, n2 = (96, 70), (416, 70)
    b = r.draw((1, 1, 1))
    b += beam(n1, t, RED, 4) + beam(n2, t, ORG, 4)
    b += spark(t, YEL, seed=3, aim=270, spread=160, n=7, halo=22, core=8, embers=6)
    b += head(n1, toward=t, style='box', sc=.85, lens=RED) + head(n2, toward=t, style='box', sc=.85, lens=ORG)
    return svg(b, 'black')


# 10 -- no head at all: beam out of a corner flare, comet trail
@variant('corner-flare')
def _():
    r = R(256, 300, 1.12)
    fr = .66
    t = r.L[2].at(fr)
    n = (458, 54)
    b = r.draw((fr, fr, fr), ghost=.3)
    b += beam(n, t, RED, 4.5)
    b += flare(n, RED, 1.0)
    b += spark(t, RED, seed=21, aim=330, spread=200, n=8, halo=20)
    return svg(b, 'black')


# 11 -- radial fan from the top-left corner
@variant('radial-fan-corner')
def _():
    r = R(262, 304, 1.05)
    fr = (.93, .6, r.L[2].f('stem_top'))
    t = [r.L[i].at(fr[i]) for i in range(3)]
    n = (62, 62)
    b = r.draw(fr)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += beam(n, t[i], c, 3.5)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += spark(t[i], c, seed=i + 30)
    b += flare(n, RED, 1.0)
    return svg(b, 'black')


# 12 -- heat gradient: white-hot at the beam, cooling to red
@variant('heat-gradient')
def _():
    r = R(258, 298, 1.1)
    t = r.L[1].at(.97)
    n = (440, 56)
    grad = ('url(#heat)')
    defs = (f'<linearGradient id="heat" gradientUnits="userSpaceOnUse" x1="176" y1="170" x2="{f1(t[0])}" y2="{f1(t[1])}">'
            '<stop offset="0" stop-color="#C2201A"/><stop offset=".35" stop-color="#FF3B30"/><stop offset=".65" stop-color="#FF7A1F"/>'
            '<stop offset=".9" stop-color="#FFD23A"/><stop offset="1" stop-color="#FFF6E8"/></linearGradient>')
    b = r.draw((1, 1, 1), grad=grad)
    b += beam(n, t, YEL, 4.5)
    b += spark(t, YEL, seed=14, aim=300, spread=220, n=9, halo=22, core=9, embers=6)
    b += head(n, toward=t, style='slim', sc=.9, lens=YEL, led=(YEL, ORG, RED))
    return svg(b, 'warm', extra_defs=defs)


# 13 -- round turret head, three coloured beams spread wide
@variant('turret-fan')
def _():
    r = R(258, 306, 1.08)
    fr = (.94, .62, r.L[2].f('stem_top'))
    t = [r.L[i].at(fr[i]) for i in range(3)]
    n = (256, 100)
    b = r.draw(fr)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += beam(n, t[i], c, 3.5)
    for i, c in zip((2, 1, 0), (RED, ORG, YEL)):
        b += spark(t[i], c, seed=i + 41)
    b += head(n, angle=0, style='turret', sc=.9)
    return svg(b, 'spot')


# 14 -- shallow from the lower left, long beam
@variant('low-angle-left')
def _():
    r = R(276, 280, 1.0)
    fr = .56
    t = r.L[2].at(fr)
    n = (64, 440)
    b = r.draw((fr, fr, fr), ghost=.3)
    b += beam(n, t, RED, 4)
    b += spark(t, RED, seed=15, aim=330, spread=200, n=8, halo=20)
    b += head(n, toward=t, style='box', sc=1.0)
    return svg(b, 'black')


# 15 -- horizontal scan plane: lit above the line, dim below
@variant('scanline')
def _():
    r = R(258, 298, 1.1)
    y = 318
    clipA = f'<clipPath id="above"><rect x="0" y="0" width="512" height="{y}"/></clipPath><clipPath id="below"><rect x="0" y="{y}" width="512" height="512"/></clipPath>'
    plane = (f'<rect x="0" y="{y - 60}" width="512" height="60" fill="url(#plane)"/>')
    defs = (clipA + f'<linearGradient id="plane" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{RED}" stop-opacity="0"/><stop offset="1" stop-color="{RED}" stop-opacity=".35"/></linearGradient>')
    b = f'<g clip-path="url(#below)">{r.draw((0,0,0), ghost=.35)}</g>'
    b += plane
    b += f'<g clip-path="url(#above)">{r.draw((1,1,1), ghost=0)}</g>'
    b += beam((56, y), (500, y), RED, 3.5)
    b += head((56, y), angle=-90, style='box', sc=1.0)
    b += spark((r.L[2].at(.2)[0], y), YEL, seed=16, n=6, halo=12, core=5, rays=(8, 16), embers=2)
    return svg(b, 'black', extra_defs=defs)


# 16 -- simplest and boldest (reads at 16 px): huge R, one beam, one spark
@variant('bold-simple')
def _():
    r = R(256, 302, 1.32)
    t = r.L[1].at(.98)
    n = (456, 56)
    b = r.draw((1, 1, 1), sw=11)
    b += beam(n, t, RED, 5)
    b += flare(n, RED, .8)
    b += spark(t, YEL, seed=17, aim=300, spread=200, n=8, halo=24, core=9, rays=(14, 30))
    return svg(b, 'black')


# 17 -- shock-ring on impact, slim head straight overhead
@variant('ripple-impact')
def _():
    r = R(258, 306, 1.08)
    fr = r.L[1].f('bowl')
    t = r.L[1].at(fr)
    n = (t[0], 112)
    b = r.draw((fr, fr, fr), ghost=.3)
    b += beam(n, t, ORG, 4)
    b += spark(t, ORG, seed=18, n=8, halo=20, core=8, ring=True)
    b += head(n, angle=0, style='slim', sc=.85, lens=ORG)
    return svg(b, 'black')


# 18 -- two heads from the sides, horizontal beams
@variant('side-by-side')
def _():
    r = R(258, 300, 1.05)
    t1 = r.L[2].at(r.L[2].f('stem_top') * .55)
    t2 = r.L[1].at(r.L[1].f('bowl'))
    n1, n2 = (54, t1[1]), (462, t2[1])
    b = r.draw((1, 1, 1))
    b += beam(n1, t1, RED, 4) + beam(n2, t2, ORG, 4)
    b += spark(t1, RED, seed=19, aim=180, spread=200, n=7, halo=18)
    b += spark(t2, ORG, seed=20, aim=0, spread=200, n=7, halo=18)
    b += head(n1, toward=t1, style='box', sc=.9, lens=RED) + head(n2, toward=t2, style='box', sc=.9, lens=ORG)
    return svg(b, 'warm')


# 19 -- ember storm: warm glow, lots of flying sparks
@variant('ember-storm')
def _():
    r = R(258, 304, 1.1)
    t = r.L[2].at(r.L[2].f('stem_top'))
    n = (404, 90)
    rng = random.Random(5)
    em = ''
    for _i in range(46):
        x, y = rng.uniform(40, 470), rng.uniform(40, 470)
        em += f'<circle cx="{f1(x)}" cy="{f1(y)}" r="{f1(rng.uniform(.8, 2.4))}" fill="{rng.choice((YEL, ORG, RED))}" opacity="{f1(rng.uniform(.25, .8))}"/>'
    fr = r.L[2].f('stem_top')
    b = em + r.draw((fr + .0, fr, fr), ghost=.3)
    b += beam(n, t, YEL, 4.5)
    b += spark(t, YEL, seed=22, aim=330, spread=240, n=12, rays=(16, 40), halo=24, core=9, embers=12)
    b += head(n, toward=t, style='box', sc=.95, lens=YEL)
    return svg(b, 'warm')


# 20 -- targeting reticle around the R
@variant('reticle')
def _():
    r = R(258, 300, 0.98)
    t = r.L[2].at(r.L[2].f('stem_top'))
    n = (424, 92)
    ring = (f'<circle cx="258" cy="300" r="204" fill="none" stroke="{ORG}" stroke-opacity=".35" stroke-width="2"/>'
            f'<circle cx="258" cy="300" r="190" fill="none" stroke="{ORG}" stroke-opacity=".18" stroke-width="1.5" stroke-dasharray="2 8"/>')
    for i in range(0, 360, 30):
        a = math.radians(i)
        ring += stroke([(258 + 196 * math.cos(a), 300 + 196 * math.sin(a)), (258 + 212 * math.cos(a), 300 + 212 * math.sin(a))], ORG, 2.5, .6)
    fr = r.L[2].f('stem_top')
    b = ring + r.draw((1, 1, 1))
    b += stroke([(t[0] - 30, t[1]), (t[0] - 16, t[1])], CREAM, 1.8, .8) + stroke([(t[0] + 16, t[1]), (t[0] + 30, t[1])], CREAM, 1.8, .8)
    b += stroke([(t[0], t[1] - 30), (t[0], t[1] - 16)], CREAM, 1.8, .8) + stroke([(t[0], t[1] + 16), (t[0], t[1] + 30)], CREAM, 1.8, .8)
    b += beam(n, t, RED, 4)
    b += spark(t, RED, seed=23, aim=330, spread=200, n=7, halo=18, embers=3)
    b += head(n, toward=t, style='turret', sc=.8)
    return svg(b, 'grid')


for i, (name, fn) in enumerate(V, 1):
    open(os.path.join(OUT, f'{i:02d}-{name}.svg'), 'w').write(fn())
print(len(V), 'variants')
