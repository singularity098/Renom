"""Round 4: variant 02 (ember rim) applied to the small and main icons, with three tracks on the small one."""
import os, re
OUT = os.path.dirname(os.path.abspath(__file__)); ASSETS = os.path.join(OUT, '..', '..')
TILE_DEFS = '<linearGradient id="rim" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#FF7A1F" stop-opacity=".75"/><stop offset="1" stop-color="#FF3B30" stop-opacity=".25"/></linearGradient>'
TILE = '<rect x="8" y="8" width="496" height="496" rx="108" fill="#0C0707" stroke="url(#rim)" stroke-width="16"/>'
BG = '#0C0707'
STEM_BOWL = 'M150 424V92H270C400 92 400 280 270 280H150'
LEG = 'M262 280L374 424'
def stroke(d, w, c): return f'<path d="{d}" fill="none" stroke="{c}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round"/>'
def svg(body): return f'<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512"><defs>{TILE_DEFS}</defs>{TILE}{body}</svg>'

plain = (stroke(LEG,68,'#FFD23A') + stroke('M150 92H270C400 92 400 280 270 280H150',68,'#FF7A1F') + stroke('M150 424V92',68,'#FF3B30'))
open(f'{OUT}/small-plain.svg','w').write(svg(plain))

# three tracks: nested strokes of the same R skeleton. red outer, orange middle, yellow core, separated by tile-coloured gaps
def tracks(widths, cols):
    s = ''
    # widths outer->inner: ring, gap, ring, gap, core
    for w, c in zip(widths, cols): s += stroke(STEM_BOWL, w, c) + stroke(LEG, w, c)
    return s
W = [112, 90, 76, 54, 40]; C = ['#FF3B30', BG, '#FF7A1F', BG, '#FFD23A']
open(f'{OUT}/small-tracks.svg','w').write(svg(tracks(W, C)))
# bolder variant: thicker rings, fewer pixels lost at 16px
W2 = [124, 96, 82, 54, 40]
open(f'{OUT}/small-tracks-bold.svg','w').write(svg(tracks(W2, C)))

# main icon with the ember-rim tile
b = open(f'{ASSETS}/renom-icon.svg').read()
b = b.replace('</defs>', TILE_DEFS + '</defs>', 1)
b = b.replace('<rect width="512" height="512" fill="url(#bg)"/>', f'<rect width="512" height="512" fill="{BG}"/>', 1)
b = re.sub(r'<rect x="1.5" y="1.5" width="509" height="509" rx="112.5" fill="none" stroke="#FFF" stroke-opacity=".13" stroke-width="3"/>',
           '<rect x="8" y="8" width="496" height="496" rx="108" fill="none" stroke="url(#rim)" stroke-width="16"/>', b)
open(f'{OUT}/main.svg','w').write(b)

def sm(f, px):
    return f'<img src="{f}.svg" width="{px}" height="{px}">'
cells = ''
for f, name in [('small-plain','Small · plain R'),('small-tracks','Small · three tracks'),('small-tracks-bold','Small · three tracks, bold'),('main','Main icon')]:
    cells += f'<div class="c"><div class="big">{sm(f,300)}</div><div class="row"><div class="d">{sm(f,48)}</div><div class="l">{sm(f,48)}</div><div class="d">{sm(f,32)}</div><div class="d">{sm(f,24)}</div><div class="d">{sm(f,16)}</div></div><p>{name}</p></div>'
open(f'{OUT}/sheet.html','w').write('<style>body{margin:0;background:#17171a;font:14px sans-serif;color:#ddd;padding:20px;width:1400px}.g{display:grid;grid-template-columns:repeat(4,1fr);gap:20px}.c{background:#1f1f23;padding:12px;border-radius:8px}.big img{display:block;margin:auto}.row{display:flex;gap:8px;justify-content:center;align-items:center;margin-top:12px}.d{background:#1f1f23;padding:4px;line-height:0}.l{background:#eee;padding:4px;line-height:0}p{text-align:center;margin:10px 0 0}</style><div class="g">'+cells+'</div>')
