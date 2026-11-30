import sys, os, math
OUT0 = sys.argv[1]
sys.argv = [sys.argv[0], '/tmp/_discard_variants']
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen as g
from gen import *
OUT = OUT0

def heat_defs(a, t):
    return (f'<linearGradient id="heat" gradientUnits="userSpaceOnUse" x1="{f1(a[0])}" y1="{f1(a[1])}" x2="{f1(t[0])}" y2="{f1(t[1])}">'
            '<stop offset="0" stop-color="#C2201A"/><stop offset=".35" stop-color="#FF3B30"/><stop offset=".65" stop-color="#FF7A1F"/>'
            '<stop offset=".9" stop-color="#FFD23A"/><stop offset="1" stop-color="#FFF6E8"/></linearGradient>')

def fade_defs(p, q, col, a0=0.0, mid=.35):
    gx = f'gradientUnits="userSpaceOnUse" x1="{f1(p[0])}" y1="{f1(p[1])}" x2="{f1(q[0])}" y2="{f1(q[1])}"'
    return (f'<linearGradient id="bf" {gx}><stop offset="0" stop-color="{col}" stop-opacity="{a0}"/><stop offset="{mid}" stop-color="{col}" stop-opacity=".35"/><stop offset="1" stop-color="{col}" stop-opacity="1"/></linearGradient>'
            f'<linearGradient id="bc" {gx}><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset=".5" stop-color="#fff" stop-opacity=".3"/><stop offset="1" stop-color="#fff" stop-opacity="1"/></linearGradient>')

def line(p, q, w, col, glow=False, op=None):
    o = f' opacity="{op}"' if op else ''
    s = f'<path d="M{f1(p[0])} {f1(p[1])}L{f1(q[0])} {f1(q[1])}" stroke="{col}" stroke-width="{w}" stroke-linecap="round" fill="none"/>'
    return f'<g filter="url(#glow)"{o}>{s}</g>' if glow else s

def fadebeam(p, q, w=2.4):
    return line(p, q, w * 3, 'url(#bf)', True, .8) + line(p, q, w, 'url(#bf)') + line(p, q, w * .4, 'url(#bc)')

def wedge(p, q, w=7):
    dx, dy = q[0]-p[0], q[1]-p[1]; L = math.hypot(dx, dy); nx, ny = -dy/L*w/2, dx/L*w/2
    pts = f'{f1(p[0])},{f1(p[1])} {f1(q[0]+nx)},{f1(q[1]+ny)} {f1(q[0]-nx)},{f1(q[1]-ny)}'
    return (f'<g filter="url(#glow)" opacity=".8"><polygon points="{pts}" fill="url(#bf)" stroke="url(#bf)" stroke-width="6" stroke-linejoin="round"/></g>'
            f'<polygon points="{pts}" fill="url(#bf)"/>' + line(p, q, 1.4, 'url(#bc)'))

def pin(p, col=YEL, r=2.4):
    return f'<g filter="url(#glow)"><circle cx="{f1(p[0])}" cy="{f1(p[1])}" r="{r*2.6}" fill="{col}" opacity=".7"/></g><circle cx="{f1(p[0])}" cy="{f1(p[1])}" r="{r}" fill="#fff"/>'

W = []
def v(name):
    def d(fn): W.append((name, fn)); return fn
    return d

def base(lit=(1,1,1), s=1.1, cx=258, cy=298):
    r = R(cx, cy, s)
    return r

def finish(r, p, q, beamfn, fr=(1,1,1), sparkkw=None, src=None, col=YEL):
    defs = heat_defs((176,170), q) + fade_defs(p, q, col)
    b = r.draw(fr, grad='url(#heat)') + beamfn(p, q)
    b += spark(q, YEL, seed=14, **(sparkkw or dict(aim=300, spread=220, n=9, halo=22, core=9, embers=6)))
    if src: b += src
    return svg(b, 'warm', extra_defs=defs)

@v('fade-offscreen')      # reference: 12's angle, hairline fading in from off-canvas, no source at all
def _():
    r = base(); q = r.L[1].at(.97); p = (498, -10)
    return finish(r, p, q, lambda p,q: fadebeam(p,q,2.2))

@v('fade-pinprick')       # a speck of light, beam grows out of it
def _():
    r = base(); q = r.L[1].at(.97); p = (462, 40)
    return finish(r, p, q, lambda p,q: fadebeam(p,q,2.2), src=pin(p, YEL, 2.2))

@v('wedge-taper')         # beam is a needle that widens toward the cut
def _():
    r = base(); q = r.L[1].at(.97); p = (470, 22)
    return finish(r, p, q, lambda p,q: wedge(p,q,8), src=pin(p, YEL, 1.8))

@v('steep-from-top')      # nearly overhead
def _():
    r = base(); q = r.L[2].at(.985); p = (400, -10)
    return finish(r, p, q, lambda p,q: fadebeam(p,q,2.4))

@v('shallow-from-right')  # low angle from the right edge
def _():
    r = base(cy=290); q = r.L[1].at(.97); p = (520, 352)
    return finish(r, p, q, lambda p,q: fadebeam(p,q,2.4), sparkkw=dict(aim=20, spread=220, n=9, halo=22, core=9, embers=6))

@v('from-below-right')    # up from underneath
def _():
    r = base(cy=290); q = r.L[1].at(.9); p = (470, 530)
    return finish(r, p, q, lambda p,q: fadebeam(p,q,2.4), sparkkw=dict(aim=40, spread=220, n=9, halo=22, core=9, embers=6))

@v('drawing-bowl')        # R half drawn; the beam tip is the hot end
def _():
    r = base(); fr = .62; q = r.L[1].at(fr); p = (470, 6)
    defs = heat_defs((176,170), q) + fade_defs(p, q, YEL)
    b = r.draw((fr,fr,fr), grad='url(#heat)', ghost=.3) + fadebeam(p, q, 2.2) + spark(q, YEL, seed=14, aim=330, spread=220, n=9, halo=22, core=9, embers=6)
    return svg(b, 'warm', extra_defs=defs)

@v('twin-hairlines')      # two threads from opposite corners meeting at the cut
def _():
    r = base(); q = r.L[1].at(.97); p1 = (500, 20); p2 = (150, 530)
    defs = heat_defs((176,170), q) + fade_defs(p1, q, YEL).replace('id="bf"', 'id="bf"').replace('id="bc"', 'id="bc"')
    d2 = fade_defs(p2, q, ORG).replace('id="bf"', 'id="bf2"').replace('id="bc"', 'id="bc2"')
    b2 = line(p2, q, 5.4, 'url(#bf2)', True, .8) + line(p2, q, 1.8, 'url(#bf2)') + line(p2, q, .8, 'url(#bc2)')
    b = r.draw((1,1,1), grad='url(#heat)') + fadebeam(p1, q, 1.8) + b2 + spark(q, YEL, seed=14, n=11, halo=24, core=9, embers=8)
    return svg(b, 'warm', extra_defs=defs + d2)

os.makedirs(OUT, exist_ok=True)
for i, (n, fn) in enumerate(W, 1):
    open(os.path.join(OUT, f'{i:02d}-{n}.svg'), 'w').write(fn())
print(len(W))
