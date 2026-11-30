import sys, os
sys.argv=[sys.argv[0], '/tmp/_d1', '/tmp/_d2']
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen2 as G
from gen2 import *
r = R(258, 298, 1.1)
xs=[p[0] for L in r.L for sub in L.subs for p in sub]; ys=[p[1] for L in r.L for sub in L.subs for p in sub]
w=1.1*9/2
print('bbox', min(xs)-w, max(xs)+w, min(ys)-w, max(ys)+w)
dx = 256-(min(xs)+max(xs))/2; dy = 256-(min(ys)+max(ys))/2
print('shift', dx, dy)
r = R(258+dx, 298+dy, 1.1)
q = r.L[1].at(.97); p = (498, -10)
defs = heat_defs((176+dx,170+dy), q) + fade_defs(p, q, YEL)
b = r.draw((1,1,1), grad='url(#heat)') + fadebeam(p, q, 2.2) + spark(q, YEL, seed=14, aim=300, spread=220, n=9, halo=22, core=9, embers=6)
out = svg(b, 'black', extra_defs=defs, name='Renom')
out = out.replace('stop-color="#0B0606"','stop-color="#050303"')
open(sys.argv[0]+'.svg','w').write(out) if False else None
open('/home/user/Renom/assets/renom-icon.svg','w').write(out)
