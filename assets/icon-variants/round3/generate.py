"""Round 3: tile/border experiments for the small (title bar) icon. Glyph is unchanged."""
import os
OUT = os.path.dirname(os.path.abspath(__file__))
GLYPH = ('<path d="M262 280L374 424" fill="none" stroke="#FFD23A" stroke-width="68" stroke-linecap="round" stroke-linejoin="round"/>'
 '<path d="M150 92H270C400 92 400 280 270 280H150" fill="none" stroke="#FF7A1F" stroke-width="68" stroke-linecap="round" stroke-linejoin="round"/>'
 '<path d="M150 424V92" fill="none" stroke="#FF3B30" stroke-width="68" stroke-linecap="round" stroke-linejoin="round"/>')

def lg(id, stops, x2=0, y2=1):
    s = ''.join(f'<stop offset="{o}" stop-color="{c}"' + (f' stop-opacity="{a}"' if a is not None else '') + '/>' for o, c, a in stops)
    return f'<linearGradient id="{id}" x1="0" y1="0" x2="{x2}" y2="{y2}">{s}</linearGradient>'

def squircle(n=5, inset=0):
    import math
    r = 256 - inset; pts = []
    for i in range(240):
        t = 2*math.pi*i/240; c, s = math.cos(t), math.sin(t)
        x = 256 + r*math.copysign(abs(c)**(2/n), c); y = 256 + r*math.copysign(abs(s)**(2/n), s)
        pts.append(f'{x:.1f},{y:.1f}')
    return 'M' + 'L'.join(pts) + 'Z'

V = {}
V['01-flat-charcoal-no-border'] = ('Flat charcoal, no border',
  '', '<rect width="512" height="512" rx="112" fill="#241E22"/>')
V['02-ember-rim'] = ('Black tile, ember rim',
  lg('b',[(0,'#FF7A1F',.75),(1,'#FF3B30',.25)]),
  '<rect x="8" y="8" width="496" height="496" rx="108" fill="#0C0707" stroke="url(#b)" stroke-width="16"/>')
V['03-slate-bevel'] = ('Slate blue, top-lit bevel',
  lg('g',[(0,'#2B3446',None),(1,'#141A26',None)]) + lg('b',[(0,'#fff',.45),(.5,'#fff',.06),(1,'#000',.5)]),
  '<rect width="512" height="512" rx="112" fill="url(#g)"/><rect x="5" y="5" width="502" height="502" rx="108" fill="none" stroke="url(#b)" stroke-width="10"/>')
V['04-mid-gray-dark-edge'] = ('Mid gray, dark edge',
  '',
  '<rect x="6" y="6" width="500" height="500" rx="112" fill="#443C41" stroke="#0A0606" stroke-width="12"/>')
V['05-double-border'] = ('Black, double hairline border',
  '',
  '<rect x="5" y="5" width="502" height="502" rx="112" fill="#0E0909" stroke="#fff" stroke-opacity=".30" stroke-width="10"/>'
  '<rect x="30" y="30" width="452" height="452" rx="90" fill="none" stroke="#fff" stroke-opacity=".12" stroke-width="6"/>')
V['06-squircle'] = ('Squircle (superellipse), soft edge',
  lg('g',[(0,'#2E2429',None),(1,'#0C0707',None)]),
  f'<path d="{squircle(5,6)}" fill="url(#g)" stroke="#fff" stroke-opacity=".25" stroke-width="12"/>')
V['07-gradient-edge'] = ('Charcoal, bright-to-dark gradient edge',
  lg('g',[(0,'#32282D',None),(1,'#120C0E',None)]) + lg('b',[(0,'#fff',.6),(1,'#fff',.03)]),
  '<rect x="7" y="7" width="498" height="498" rx="110" fill="url(#g)" stroke="url(#b)" stroke-width="14"/>')
V['08-warm-brown-glow'] = ('Warm brown with inner glow',
  '<radialGradient id="g" cx=".5" cy=".5" r=".75"><stop offset="0" stop-color="#4A3430"/><stop offset="1" stop-color="#1A0F0F"/></radialGradient>',
  '<rect x="6" y="6" width="500" height="500" rx="112" fill="url(#g)" stroke="#FF7A1F" stroke-opacity=".35" stroke-width="12"/>')
V['09-tight-corners'] = ('Tighter corners, bold border',
  '',
  '<rect x="9" y="9" width="494" height="494" rx="64" fill="#1A1316" stroke="#fff" stroke-opacity=".38" stroke-width="18"/>')
V['10-pillowy-round'] = ('Very round (near-circle), subtle',
  lg('g',[(0,'#2A2024',None),(1,'#0A0606',None)]),
  '<rect x="6" y="6" width="500" height="500" rx="176" fill="url(#g)" stroke="#fff" stroke-opacity=".22" stroke-width="12"/>')

def svg(defs, tile):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512"><defs>{defs}</defs>{tile}{GLYPH}</svg>')

for k, (name, defs, tile) in V.items():
    open(f'{OUT}/{k}.svg', 'w').write(svg(defs, tile))

# contact sheet (HTML), rendered to PNG separately
cells = ''
for k, (name, _, _) in V.items():
    s = open(f'{OUT}/{k}.svg').read()
    cells += (f'<div class="c"><div class="big">{s}</div><div class="row"><div class="d">{s.replace("512\" height=\"512","48\" height=\"48")}</div>'
              f'<div class="l">{s.replace("512\" height=\"512","48\" height=\"48")}</div>'
              f'<div class="d">{s.replace("512\" height=\"512","24\" height=\"24")}</div></div><p>{k[:2]} · {name}</p></div>')
html = ('<style>body{margin:0;background:#17171a;font:14px sans-serif;color:#ddd;padding:24px;width:1500px}'
 '.g{display:grid;grid-template-columns:repeat(5,1fr);gap:24px}.c{background:#1f1f23;padding:14px;border-radius:8px}'
 '.big svg{width:240px;height:240px;display:block;margin:auto}.row{display:flex;gap:10px;justify-content:center;align-items:center;margin-top:10px}'
 '.d{background:#1f1f23;padding:6px}.l{background:#eee;padding:6px}p{text-align:center;margin:10px 0 0;font-size:13px}</style>'
 f'<div class="g">{cells}</div>')
open(f'{OUT}/contact-sheet.html','w').write(html)
