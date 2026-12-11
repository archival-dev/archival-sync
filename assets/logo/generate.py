# Writes the logomark SVGs: python3 generate.py <output directory>
import math, sys
OUT = sys.argv[1]
SIL = "M20.005 9.63L83.294 6.958L85.805 1.981L128 0L126.258 128L40.777 120.755L0 112.871Z"
PAGE = "M20.005 9.63L83.294 6.958L85.805 1.981L28.304 115.831L0 112.871Z"
CARD = "M85.805 1.981L128 0L124.693 126.007L28.304 115.831Z"
EDGE = "M0 112.871L28.304 115.831L124.693 126.007L128 0L126.258 128L40.777 120.755Z"

def arrow(cx, cy, deg, L=80, s=6.5, h=19, hl=25):
    a = L / 2
    pts = [(-a, 0), (-a + hl, -h), (-a + hl, -s), (a - hl, -s), (a - hl, -h), (a, 0),
           (a - hl, h), (a - hl, s), (-a + hl, s), (-a + hl, h)]
    r = math.radians(deg)
    out = [(cx + x * math.cos(r) - y * math.sin(r), cy + x * math.sin(r) + y * math.cos(r)) for x, y in pts]
    return "M" + "L".join(f"{x:.2f} {y:.2f}" for x, y in out) + "Z"

A = arrow(62, 64, 3)
J = 'stroke-width="5" stroke-linejoin="round"'

def mark(page, card, edge, wall, deep, defs="", extra=""):
    return f'''{defs}<path d="{EDGE}" fill="{edge}"/>
  <path d="{PAGE}" fill="{page}"/>
  <path d="{CARD}" fill="{card}"/>{extra}
  <mask id="cut" maskUnits="userSpaceOnUse" x="0" y="0" width="128" height="128"><path d="{A}" fill="#fff" stroke="#fff" {J}/></mask>
  <path d="{A}" fill="{wall}" stroke="{wall}" {J}/>
  <g mask="url(#cut)"><path d="{A}" fill="{deep}" stroke="{deep}" {J} transform="translate(2.2 3.4)"/></g>'''

def svg(body, box="0 0 128 128", size=128, title="Archival Sync logomark"):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="{box}">\n  <title>{title}</title>\n  {body}\n</svg>\n'

open(f"{OUT}/archival-sync-logomark.svg", "w").write(svg(mark("#8ed1c0", "#b784e6", "#5f4a8a", "#3d4450", "#1d2027")))
open(f"{OUT}/archival-sync-logomark-mono.svg", "w").write(svg(mark("#F7F7F7", "#909090", "#393939", "#6a6a6a", "#3a3a3a")))

sil = f'''<mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="128" height="128">
    <path d="{SIL}" fill="#fff"/>
    <path d="{A}" fill="#000" stroke="#000" {J}/>
  </mask>
  <path d="{SIL}" fill="#000" mask="url(#m)"/>'''
open(f"{OUT}/archival-sync-silhouette.svg", "w").write(svg(sil))

defs = '''<defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2a2533"/><stop offset="1" stop-color="#15121e"/></linearGradient>
    <linearGradient id="page" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#a9e6d6"/><stop offset="1" stop-color="#6fbfae"/></linearGradient>
    <linearGradient id="card" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#cfa2f5"/><stop offset="0.6" stop-color="#b17de3"/><stop offset="1" stop-color="#9a63d1"/></linearGradient>
    <linearGradient id="edge" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#3f7d72"/><stop offset="0.3" stop-color="#6a47a3"/><stop offset="1" stop-color="#553488"/></linearGradient>
    <linearGradient id="deep" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#14161c"/><stop offset="1" stop-color="#2a2f3a"/></linearGradient>
    <linearGradient id="sheen" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="0.35"/><stop offset="0.5" stop-color="#fff" stop-opacity="0"/></linearGradient>
    <filter id="drop" x="-30%" y="-30%" width="160%" height="170%"><feDropShadow dx="0" dy="5" stdDeviation="5" flood-color="#000" flood-opacity="0.55"/></filter>
    <filter id="inner" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="1.6"/></filter>
  </defs>
  '''
sheen = f'''
  <path d="{PAGE}" fill="url(#sheen)"/>
  <path d="{CARD}" fill="url(#sheen)" opacity="0.7"/>
  <path d="M85.805 1.981L28.304 115.831" stroke="#fff" stroke-opacity="0.35" stroke-width="0.8"/>
  <path d="M20.005 9.63L83.294 6.958M85.805 1.981L128 0" stroke="#fff" stroke-opacity="0.6" stroke-width="0.9" fill="none"/>'''
inner = mark("url(#page)", "url(#card)", "url(#edge)", "#4b5262", "url(#deep)", extra=sheen)
inner += f'\n  <g mask="url(#cut)"><path d="{A}" fill="none" stroke="#000" stroke-opacity="0.55" stroke-width="7" filter="url(#inner)" transform="translate(0 1.5)"/></g>'
app = f'''{defs}<rect x="100" y="100" width="824" height="824" rx="186" fill="url(#bg)"/>
  <rect x="100.5" y="100.5" width="823" height="823" rx="185.5" fill="none" stroke="#fff" stroke-opacity="0.12"/>
  <g transform="translate(214 206) scale(4.65)" filter="url(#drop)">
  {inner}
  </g>'''
open(f"{OUT}/archival-sync-app-icon.svg", "w").write(svg(app, "0 0 1024 1024", 1024, "Archival Sync app icon"))

FOLD = "M85.805 1.981L28.304 115.831"
INNER = "M0 112.871L28.304 115.831L124.693 126.007L128 0"

def outline(color, w, fill="none", inner=True):
    lines = f'<path d="{FOLD}" fill="none" stroke="{color}" stroke-width="{w}" stroke-linecap="round" mask="url(#o)"/>'
    if inner:
        lines += f'\n  <path d="{INNER}" fill="none" stroke="{color}" stroke-width="{w * 0.6}" stroke-linejoin="round" mask="url(#o)"/>'
    return f'''<mask id="o" maskUnits="userSpaceOnUse" x="-10" y="-10" width="148" height="148"><rect x="-10" y="-10" width="148" height="148" fill="#fff"/><path d="{A}" fill="#000" stroke="#000" stroke-width="{w}" stroke-linejoin="round"/></mask>
  <path d="{SIL}" fill="{fill}" stroke="{color}" stroke-width="{w}" stroke-linejoin="round"/>
  {lines}
  <path d="{A}" fill="none" stroke="{color}" stroke-width="{w}" stroke-linejoin="round"/>'''

app = f'''<defs><linearGradient id="bg" x1="0" y1="0" x2="0.35" y2="1"><stop offset="0" stop-color="#3fb6a0"/><stop offset="0.55" stop-color="#7a5fd0"/><stop offset="1" stop-color="#9a4fd6"/></linearGradient></defs>
  <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#bg)"/>
  <rect x="102" y="102" width="820" height="820" rx="184" fill="none" stroke="#fff" stroke-opacity="0.25" stroke-width="4"/>
  <g transform="translate(294 290) scale(3.4)">
  {outline("#fff", 4.2, "rgba(255,255,255,0.14)")}
  </g>'''
open(f"{OUT}/archival-sync-app-icon-outline.svg", "w").write(svg(app, "0 0 1024 1024", 1024, "Archival Sync app icon"))

tray = f'''<g transform="translate(7.5 7.5) scale(0.2266)">
  {outline("#000", 9, inner=False)}
  </g>'''
open(f"{OUT}/archival-sync-tray.svg", "w").write(svg(tray, "0 0 44 44", 44, "Archival Sync menu bar icon"))
