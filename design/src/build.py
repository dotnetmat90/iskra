#!/usr/bin/env python3
"""Builds the Iskra design pages (design/*.html). Usage: python3 design/src/build.py design
Icons: Papirus icon theme (GPL-3.0), see icons/README.md."""
import base64, math, os, sys
D = os.path.dirname(os.path.abspath(__file__)); S = os.path.dirname(D); OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
WP = open(D + '/assets/wp.b64').read(); TH = {k: open(f'{D}/assets/{k}.b64').read() for k in ['th1', 'th2']}
CSS = open(D + '/common.css').read().replace('__WP__', WP) + '''
img.ic{display:block;flex:none}
:root[data-theme=light] img.sym{filter:invert(.82)}
.wave{display:flex;align-items:center;gap:3px;height:34px}
.wave i{width:4px;border-radius:2px;background:linear-gradient(#9fd0ff,#7c5cff);animation:w 1.1s ease-in-out infinite}
@keyframes w{0%,100%{transform:scaleY(.35)}50%{transform:scaleY(1)}}
.ghost{color:rgba(233,236,242,.38)}
.sel{background:rgba(61,158,245,.32)}
.chip{height:26px;display:inline-flex;align-items:center;gap:6px;padding:0 10px;border-radius:13px;font-size:12px;background:var(--acc-soft);color:var(--t1);box-shadow:inset 0 0 0 1px var(--acc-line)}
.tbl{width:100%;border-collapse:collapse;font-size:12.5px}
.tbl td,.tbl th{height:32px;padding:0 10px;text-align:left;white-space:nowrap}
.tbl th{font-weight:600;font-size:11.5px;color:var(--t3);height:28px}
.tbl tr.s td{background:var(--acc);color:#fff}.tbl tr.s td:first-child{border-radius:8px 0 0 8px}.tbl tr.s td:last-child{border-radius:0 8px 8px 0}
'''
SPRITE = open(D + '/sprite.svg').read()
ICONS = {}
for f in os.listdir(D + '/icons'):
    ICONS[f[:-4]] = 'data:image/svg+xml;base64,' + base64.b64encode(open(f'{D}/icons/{f}', 'rb').read()).decode()

def ic(n, s=24, st=''):
    sym = ' sym' if n.startswith(('ac-', 'tr-')) else ''
    return f'<img class="ic{sym}" src="{ICONS[n]}" width="{s}" height="{s}" style="{st}" alt="">'

def u(name, s=18, style=''):
    return f'<svg class="i" width="{s}" height="{s}" style="{style}"><use href="#{name}"/></svg>'

def assistant_icon(s=24):  # Iskra Assistant app icon, drawn in the flat Papirus style
    return f'<span style="width:{s}px;height:{s}px;border-radius:{s*.22:.0f}px;background:#7e57c2;display:flex;align-items:center;justify-content:center;color:#fff;box-shadow:inset 0 -{s*.06:.1f}px 0 rgba(0,0,0,.18);flex:none">{u("spark",int(s*.6))}</span>'

PAGES = [('installer', 'Installer'), ('boot', 'Boot'), ('desktop', 'Desktop'), ('files', 'Files'), ('launcher', 'Launcher'), ('settings', 'Settings'), ('login', 'Login'), ('apps', 'Apps')]
MONO = "font-family:'JetBrains Mono',ui-monospace,Menlo,monospace"

def ctl():
    return f'<div class="ctl">{"".join(f"<b>{ic(n,16)}</b>" for n in ["ac-window-minimize","ac-window-maximize"])}<b class="x">{ic("ac-window-close",16)}</b></div>'

def hb(icon, title, rest='', mid=''):
    return f'<div class="hb mat-strong" style="border:0;border-bottom:1px solid var(--hair);border-radius:0">{icon}<div class="ttl">{title}{(" <span>— " + rest + "</span>") if rest else ""}</div>{mid}{ctl()}</div>'

def panel(running=('gen-system-file-manager', 'gen-utilities-terminal', 'gen-web-browser'), active='gen-system-file-manager', listening=False):
    apps = ['gen-system-file-manager', 'gen-utilities-terminal', 'gen-web-browser', 'gen-accessories-text-editor', 'gen-multimedia-audio-player', 'gen-multimedia-photo-viewer', 'gen-utilities-system-monitor', 'gen-preferences-system', 'gen-system-software-install']
    tiles = ''.join(f'<span class="pt{" run" if a in running else ""}{" act" if a == active else ""}">{ic(a,32)}</span>' for a in apps)
    mic = ('background:linear-gradient(135deg,#7c5cff,#3d9ef5);color:#fff;box-shadow:0 0 0 4px rgba(124,92,255,.25)' if listening else 'background:var(--hover)')
    tray = ''.join(f'<span class="ti">{ic(n,18)}</span>' for n in ['tr-clipboard', 'tr-kdeconnect-tray', 'tr-bluetooth-active', 'tr-network-wireless-signal-excellent', 'tr-audio-volume-high', 'tr-battery-080', 'tr-update', 'tr-notification'])
    return f'''<div class="panel mat" style="height:54px">
 <span class="pt" style="color:#fff">{u("spark",22)}</span>
 <div class="psearch" style="width:270px;height:38px">{u("u-search",16)}Search or ask<span style="margin-left:auto;width:28px;height:28px;border-radius:9px;display:flex;align-items:center;justify-content:center;{mic}">{u("u-mic",16)}</span></div>
 <div style="width:1px;height:26px;background:var(--hair-2);margin:0 6px"></div>
 <div style="display:flex;gap:2px">{tiles}</div>
 <div style="flex:1"></div>
 <div class="tray">{tray}</div>
 <div class="clk"><b>18:40</b><span class="m2">Sat 28 Nov</span></div>
</div>'''

def screen(cap, inner):
    return f'<div class="cap">{cap}</div><div class="fit"><div class="screen">{inner}</div></div>'

def page(key, title, sub, body):
    nav = ''.join(f'<a href="{k}.html" class="{"on" if k == key else ""}">{n}</a>' for k, n in PAGES)
    return f'''<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Iskra — {title}</title><link href="https://fonts.googleapis.com/css2?family=Inter:wght@200;300;400;500;600;700&family=JetBrains+Mono:wght@400;500&display=swap" rel="stylesheet">
<style>{CSS}</style></head><body>{SPRITE}
<div class="top"><div><h1>Iskra · {title}</h1><p>{sub}</p></div><nav>{nav}</nav><button onclick="var r=document.documentElement;r.dataset.theme=r.dataset.theme=='light'?'':'light';this.textContent=r.dataset.theme=='light'?'Dark':'Light'">Light</button></div>
{body}
<script>function fit(){{document.querySelectorAll('.fit').forEach(f=>{{const s=f.querySelector('.screen');const k=Math.min(1,f.clientWidth/1280);s.style.transform='scale('+k+')';f.style.height=(800*k)+'px'}})}}addEventListener('resize',fit);fit();</script></body></html>'''

B = {}
exec(open(D + '/pages.py').read())
for k, n in PAGES:
    t, s, b = B[k]
    open(f'{OUT}/{k}.html', 'w').write(page(k, t, s, b)); print('wrote', k)
