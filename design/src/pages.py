# Page bodies for build3.py.
def place(icon, label, on=False, n=''):
    st = 'background:var(--acc-soft);color:var(--t1)' if on else ''
    return f'<div style="display:flex;align-items:center;gap:9px;height:30px;padding:0 9px;border-radius:8px;font-size:12.5px;{st}">{ic(icon,20)}{label}<span class="mu" style="margin-left:auto;font-size:11px">{n}</span></div>'

def sec(t, extra=''):
    return f'<div style="font-size:11px;font-weight:600;color:var(--t3);padding:10px 9px 3px;display:flex">{t}{extra}</div>'

def sidebar(on='Documents'):
    rows = [('pl-user-home','Home'),('pl-user-blue-desktop','Desktop'),('pl-folder-blue-documents','Documents'),('pl-folder-blue-download','Downloads','4'),('pl-folder-blue-pictures','Pictures'),('pl-folder-blue-music','Music'),('pl-folder-blue-videos','Videos'),('pl-user-trash-full','Trash','1.1 GB')]
    p = ''.join(place(r[0], r[1], r[1] == on, r[2] if len(r) > 2 else '') for r in rows)
    pins = place('pl-folder-blue-git','iskra') + place('pl-folder-orange','Taxes 2026') + place('pl-folder-violet','Design')
    dev = place('pl-drive','System','') + place('pl-network-workgroup','Network')
    tags = '<div style="display:flex;gap:9px;padding:6px 9px">' + ''.join(f'<span style="width:10px;height:10px;border-radius:50%;background:{c}"></span>' for c in ['#ef4b5c','#f5a524','#2fbf71','#3d9ef5','#8b5cf6']) + '</div>'
    return f'<div style="width:196px;flex:none;background:var(--win-2);border-right:1px solid var(--hair);padding:6px 6px;overflow:hidden">{sec("Places")}{p}{sec("Pinned")}{pins}{sec("Devices")}{dev}{sec("Tags")}{tags}</div>'

def toolbar(path, view='icons', search=None):
    crumbs = ''.join(f'{ic("ac-go-next",12) if i else ""}<span style="padding:3px 7px;border-radius:6px;{"background:var(--press);font-weight:600" if i == len(path)-1 else "color:var(--t2)"}">{p}</span>' for i, p in enumerate(path))
    sbox = (f'<div class="field" style="width:300px;background:var(--acc-soft);box-shadow:inset 0 0 0 1.5px var(--acc-line);color:var(--t1)">{assistant_icon(18)}{search}<span class="mu" style="margin-left:auto">{u("u-x",14)}</span></div>'
            if search else f'<div class="field" style="width:150px">{ic("ac-edit-find",16)}Search<span style="margin-left:auto" class="mu">{u("u-mic",14)}</span></div>')
    vb = lambda n, on: f'<span class="ib {"on" if on else ""}" style="width:30px;height:28px">{ic(n,16)}</span>'
    return f'''<div style="height:44px;display:flex;align-items:center;gap:4px;padding:0 10px;border-bottom:1px solid var(--hair)">
<span class="ib">{ic("ac-go-previous",16)}</span><span class="ib" style="opacity:.4">{ic("ac-go-next",16)}</span>
<div style="display:flex;align-items:center;gap:2px;height:30px;padding:0 6px;margin-left:4px;border-radius:9px;background:var(--sunk);font-size:12.5px;flex:1;min-width:0;overflow:hidden;white-space:nowrap">{ic("pl-user-home",16)}{crumbs}</div>
<div class="seg2" style="margin-left:6px">{vb("ac-view-list-icons", view=="icons")}{vb("ac-view-list-details", view=="details")}</div>
<span class="ib">{ic("ac-view-split-left-right",16)}</span>{sbox}<span class="ib">{ic("ac-application-menu",16)}</span></div>'''

def fitem(icon, name, sub, sel=False, s=56, thumb=None):
    st = 'background:var(--acc-soft);box-shadow:inset 0 0 0 1px var(--acc-line)' if sel else ''
    pic = (f'<div style="width:{s+16}px;height:{s}px;border-radius:5px;background:url(data:image/jpeg;base64,{TH[thumb]}) center/cover;box-shadow:0 0 0 1px rgba(255,255,255,.25),0 3px 8px rgba(0,0,0,.4)"></div>' if thumb else ic(icon, s))
    return f'<div style="display:flex;flex-direction:column;align-items:center;gap:5px;padding:8px 2px 6px;border-radius:10px;{st}">{pic}<div style="font-size:12px;text-align:center;line-height:1.25">{name}</div><div class="mu" style="font-size:10.5px">{sub}</div></div>'

# ---------- desktop A: working ----------
items = [('pl-folder-blue-git','iskra','22 items'),('pl-folder-orange','Taxes 2026','6 items'),('pl-folder-violet','Design','31 items'),('pl-folder-green','Work','14 items'),
         ('mt-text-markdown','Release notes.md','9 KB',True),('mt-application-pdf','Lease 2026.pdf','212 KB'),(None,'Dusk.jpg','1.2 MB',False,'th1'),(None,'Night.jpg','980 KB',False,'th2'),
         ('mt-application-vnd.oasis.opendocument.spreadsheet','Budget.ods','31 KB'),('mt-application-vnd.oasis.opendocument.presentation','Talk.odp','2.1 MB'),('mt-text-x-rust','main.rs','6 KB'),('mt-application-zip','backup.zip','48 MB'),
         ('mt-video-mp4','Demo.mp4','86 MB'),('mt-audio-x-generic','Memo.ogg','3 MB'),('mt-application-x-shellscript','build.sh','4 KB'),('mt-text-plain','todo.txt','1 KB')]
grid = ''.join(fitem(i[0], i[1], i[2], len(i) > 3 and i[3], 52, i[4] if len(i) > 4 else None) for i in items)
inspector = f'''<div style="width:232px;flex:none;border-left:1px solid var(--hair);padding:14px;display:flex;flex-direction:column;gap:10px;background:var(--win-2)">
<div style="height:120px;border-radius:10px;background:var(--sunk);display:flex;align-items:center;justify-content:center">{ic("mt-text-markdown",84)}</div>
<div><div style="font-size:14px;font-weight:600">Release notes.md</div><div class="mu" style="font-size:11.5px">Markdown · 9.1 KB · today 18:40</div></div>
<div style="border-radius:10px;padding:10px;background:linear-gradient(180deg,rgba(124,92,255,.14),rgba(124,92,255,.05));box-shadow:inset 0 0 0 1px rgba(124,92,255,.28)">
<div style="display:flex;align-items:center;gap:7px;font-size:11.5px;font-weight:600;color:#c4b2ff">{assistant_icon(16)}Summary</div>
<div style="font-size:12px;line-height:1.5;margin-top:6px" class="m2">Release notes for Iskra 0.2: new panel, voice assistant, Files with split view. 3 open TODOs.</div>
<div style="display:flex;gap:6px;margin-top:8px;flex-wrap:wrap"><span class="chip" style="height:22px;font-size:11px">Show TODOs</span><span class="chip" style="height:22px;font-size:11px">Translate</span></div></div>
<div style="font-size:11.5px;display:grid;grid-template-columns:auto 1fr;gap:5px 10px"><span class="mu">Where</span><span>Documents</span><span class="mu">Tags</span><span>Work</span><span class="mu">Opens with</span><span style="display:flex;gap:5px;align-items:center">{ic("gen-accessories-text-editor",14)}Editor</span></div></div>'''
files_win = f'''<div class="win" style="left:28px;top:24px;width:900px;height:560px">{hb(ic("gen-system-file-manager",20),"Documents","Files")}
<div style="flex:1;display:flex;min-height:0">{sidebar()}<div style="flex:1;display:flex;flex-direction:column;min-width:0">{toolbar(["Home","Documents"])}
<div style="flex:1;padding:10px;display:grid;grid-template-columns:repeat(auto-fill,minmax(84px,1fr));gap:2px;align-content:start;overflow:hidden">{grid}</div>
<div style="height:28px;display:flex;align-items:center;gap:12px;padding:0 12px;border-top:1px solid var(--hair);font-size:11.5px" class="m2">16 items · 1 selected<span style="margin-left:auto">1.4 GB free</span></div></div>{inspector}</div></div>'''

term = f'''<div class="win" style="left:470px;top:318px;width:600px;height:346px;background:rgba(14,16,22,.94)">{hb(ic("gen-utilities-terminal",20),"~/projects/api","Terminal")}
<div style="padding:12px 14px;{MONO};font-size:12px;line-height:1.7;color:#e3e6ee">
<div><span style="color:#5fd3a3">user@iskra</span> <span style="color:#7aa7ff">~/projects/api</span> <span class="mu">main ●</span></div>
<div>$ cargo test</div><div><span class="mu">running 48 tests</span></div><div>test api::auth::expired_token ... <span style="color:#ff7b86">FAILED</span></div>
<div><span class="mu">test result:</span> <span style="color:#ff7b86">FAILED</span>. 47 passed; 1 failed</div>
<div style="margin:8px 0;padding:8px 10px;border-radius:8px;background:rgba(124,92,255,.12);box-shadow:inset 0 0 0 1px rgba(124,92,255,.3);font-family:Inter,sans-serif;font-size:12px;display:flex;gap:8px;align-items:flex-start">{assistant_icon(16)}<div style="flex:1"><b style="font-weight:600">expired_token</b> depends on the real clock; freeze it with <code style="{MONO}">MockClock</code>.<div style="margin-top:6px;display:flex;gap:6px"><span class="chip" style="height:22px;font-size:11px">Apply fix</span><span class="chip" style="height:22px;font-size:11px;background:transparent">Explain</span></div></div></div>
<div><span style="color:#5fd3a3">user@iskra</span> <span style="color:#7aa7ff">~/projects/api</span> $ git com<span class="ghost">mit -am "test: freeze clock in expired_token"</span> <span class="kbd" style="font-family:Inter">Tab</span></div></div></div>'''

def widget(x, y, w, inner, h=None):
    return f'<div class="mat" style="position:absolute;left:{x}px;top:{y}px;width:{w}px;{f"height:{h}px;" if h else ""}border-radius:18px;padding:14px 16px;color:#fff">{inner}</div>'

cal_days = ''.join(f'<span style="{"background:var(--acc);border-radius:50%;font-weight:600" if d == 28 else ("opacity:.4" if d < 1 or d > 30 else "")}">{(d - 1) % 31 + 1 if d < 1 else (d if d <= 30 else d - 30)}</span>' for d in range(-5, 37))
brief = widget(944, 24, 312, f'''<div style="display:flex;align-items:center;gap:8px;font-size:12px;font-weight:600">{assistant_icon(18)}Today<span style="margin-left:auto;font-weight:400;opacity:.6">updated 18:38</span></div>
<div style="font:300 40px Inter,system-ui,sans-serif;letter-spacing:-.03em;margin-top:6px">18:40</div><div style="font-size:12.5px;opacity:.75">Saturday, 28 November</div>
<div style="display:flex;flex-direction:column;gap:9px;margin-top:12px;font-size:12.5px">
<div style="display:flex;gap:9px">{ic("gen-office-calendar",20)}<div>Pay Telia invoice (349 kr)<div style="opacity:.6;font-size:11.5px">due Monday · reminder set by voice</div></div></div>
<div style="display:flex;gap:9px">{ic("gen-system-software-install",20)}<div>Iskra 0.2.1 is ready<div style="opacity:.6;font-size:11.5px">installs at next restart</div></div></div>
<div style="display:flex;gap:9px">{ic("gen-utilities-terminal",20)}<div>1 test failing in api<div style="opacity:.6;font-size:11.5px">fix suggested in Terminal</div></div></div></div>
<div style="display:flex;gap:6px;margin-top:12px"><span class="btn" style="height:28px;background:rgba(255,255,255,.14);color:#fff">{u("u-mic",14)}Ask about my day</span></div>''')
cpu = ' '.join(f'{i*12},{40 - (18 + 14 * math.sin(i * .9) + (i * 7 % 9)):.0f}' for i in range(22))
mon = widget(944, 352, 312, f'''<div style="display:flex;align-items:center;gap:8px;font-size:12px;font-weight:600">{ic("gen-utilities-system-monitor",18)}System<span style="margin-left:auto;font-weight:400;opacity:.6">CPU 23% · RAM 2.1 / 4 GB</span></div>
<svg width="280" height="46" style="margin-top:8px"><polyline points="{cpu}" fill="none" stroke="#7fc4ff" stroke-width="2" stroke-linejoin="round"/><polyline points="{cpu} 252,46 0,46" fill="rgba(127,196,255,.18)" stroke="none"/></svg>
<div style="display:flex;justify-content:space-between;font-size:11.5px;opacity:.7;margin-top:4px"><span>cargo 61%</span><span>files 9%</span><span>orbital 4%</span></div>''')
music = widget(944, 500, 312, f'''<div style="display:flex;align-items:center;gap:12px"><div style="width:52px;height:52px;border-radius:10px;background:url(data:image/jpeg;base64,{TH["th2"]}) center/cover"></div>
<div style="flex:1;min-width:0"><div style="font-size:13px;font-weight:600">Midnight drive</div><div style="font-size:11.5px;opacity:.65">Synth radio · Music</div>
<div style="height:3px;border-radius:2px;background:rgba(255,255,255,.2);margin-top:8px"><div style="width:40%;height:3px;border-radius:2px;background:#fff"></div></div></div>
<span style="opacity:.8">{u("u-prev",16)}</span><span>{u("u-pause",18)}</span><span style="opacity:.8">{u("u-next",16)}</span></div>''')
desk_a = files_win + term + brief + mon + music + panel(running=('gen-system-file-manager', 'gen-utilities-terminal', 'gen-multimedia-audio-player', 'gen-web-browser'))

# ---------- desktop B: voice ----------
bars = ''.join(f'<i style="height:{10 + 22 * abs(math.sin(i * .7)):.0f}px;animation-delay:{i * .07:.2f}s"></i>' for i in range(26))
step = lambda icon, t, sub: f'<div style="display:flex;align-items:center;gap:12px;padding:9px 10px;border-radius:10px;background:var(--hover)">{icon}<div style="flex:1"><div style="font-size:13px">{t}</div><div class="mu" style="font-size:11.5px">{sub}</div></div>{u("u-check",16,"color:var(--ok)")}</div>'
voice = f'''<div style="position:absolute;inset:0;background:rgba(4,6,14,.38)"></div>
<div class="mat-strong" style="position:absolute;left:50%;transform:translateX(-50%);bottom:84px;width:600px;border-radius:24px;padding:18px 20px;box-shadow:var(--shadow)">
<div style="display:flex;align-items:center;gap:14px">{assistant_icon(34)}<div class="wave">{bars}</div><span class="mu" style="margin-left:auto;font-size:12px">Listening · release <span class="kbd">Super</span> to stop</span></div>
<div style="font-size:17px;line-height:1.45;margin-top:14px;letter-spacing:-.005em">“Move this week’s invoices from Downloads into Taxes 2026 <span class="mu">and remind me to pay the Telia one on Monday”</span></div>
<div style="font-size:11.5px;font-weight:600;color:var(--t3);margin:16px 2px 8px">Iskra will</div>
<div style="display:flex;flex-direction:column;gap:6px">
{step(ic("mt-application-pdf",26),"Move 3 invoices to Taxes 2026","invoice-1142.pdf, invoice-1143.pdf, telia-nov.pdf")}
{step(ic("gen-office-calendar",26),"Add reminder: Pay Telia invoice (349 kr)","Monday 30 Nov, 09:00")}</div>
<div style="display:flex;gap:8px;margin-top:14px;align-items:center"><span class="mu" style="font-size:11.5px">{u("u-shield",14,"display:inline-block;vertical-align:-3px")} Runs on this computer · nothing is sent online</span><span style="flex:1"></span><span class="btn ghost">Cancel</span><span class="btn out">Edit</span><span class="btn pri">Do it <span class="kbd" style="background:rgba(255,255,255,.2);color:#fff">↵</span></span></div></div>'''
desk_b = files_win.replace('class="win"', 'class="win inactive"', 1) + brief + voice + panel(listening=True)

# ---------- desktop C: select text anywhere ----------
para = 'Iskra 0.2 brings a new desktop. The panel floats above your windows, the launcher understands plain questions, and Files can split, tab and summarize.'
editor = f'''<div class="win" style="left:120px;top:44px;width:820px;height:600px">{hb(ic("gen-accessories-text-editor",20),"Release notes.md","Editor",f'<span class="btn" style="margin-left:12px;height:28px">{ic("ac-document-share",15)}Share</span>')}
<div style="display:flex;flex:1;min-height:0;background:var(--win)"><div style="width:46px;padding-top:26px;text-align:right;padding-right:10px;{MONO};font-size:11.5px;line-height:2.2" class="mu">1<br>2<br>3<br>4<br>5<br>6<br>7<br>8<br>9</div>
<div style="padding:22px 30px;flex:1;font-size:14px;line-height:1.85">
<div style="font:600 22px Inter,system-ui,sans-serif;letter-spacing:-.015em;margin-bottom:10px">Release notes 0.2</div>
<div class="m2"><span class="sel" style="color:var(--t1)">{para}</span></div><br>
<div style="font-weight:600">What’s new</div><div class="m2">• Voice: hold Super and speak<br>• Quick settings and notifications in one place<br>• Light and dark themes</div></div></div>
<div class="mat-strong" style="position:absolute;left:150px;top:150px;display:flex;gap:2px;padding:4px;border-radius:12px;box-shadow:var(--shadow);font-size:12.5px">
{"".join(f'<span class="btn ghost" style="height:30px;color:var(--t1);{s}">{t}</span>' for t,s in [(assistant_icon(16)+"Rewrite","background:var(--press)"),("Shorter",""),("Translate",""),("Explain",""),("Ask…","")])}
<span style="width:1px;background:var(--hair-2);margin:4px 2px"></span><span class="btn ghost" style="height:30px;color:var(--t1)">{ic("ac-edit-copy",15)}</span></div>
<div class="mat-strong" style="position:absolute;left:150px;top:200px;width:520px;border-radius:14px;padding:14px;box-shadow:var(--shadow)">
<div style="font-size:11.5px;font-weight:600;color:#c4b2ff;display:flex;gap:7px;align-items:center">{assistant_icon(16)}Rewrite · friendlier<span class="mu" style="margin-left:auto;font-weight:400">3 versions</span></div>
<div style="font-size:13.5px;line-height:1.6;margin-top:8px">Iskra 0.2 gives you a whole new desktop: a panel that floats over your work, a launcher you can simply ask, and Files that splits, tabs and sums things up for you.</div>
<div style="display:flex;gap:6px;margin-top:12px"><span class="btn pri" style="height:28px">Replace</span><span class="btn" style="height:28px">Insert below</span><span class="btn ghost" style="height:28px">Try again</span><span class="btn ghost" style="height:28px;margin-left:auto">{u("u-left",14)}2 / 3{u("u-right",14)}</span></div></div></div>'''
desk_c = editor + brief + panel(running=('gen-accessories-text-editor', 'gen-system-file-manager'), active='gen-accessories-text-editor')

B['desktop'] = ('Desktop', 'Rich KDE-style desktop with the assistant built in: daily brief, inline terminal help, voice, and AI on any selected text.',
  screen('<b>Working.</b> Files with an AI summary in the inspector, Terminal explaining a failing test and suggesting the next command, widgets for the day, system and music.', desk_a)
  + screen('<b>Voice.</b> Hold Super (or say “Hey Iskra”), speak, and see exactly what will happen before it runs.', desk_b)
  + screen('<b>Select text in any app.</b> A small toolbar offers Rewrite, Shorter, Translate, Explain and Ask; results replace or insert in place.', desk_c))

# ---------- Files: natural-language search ----------
rows = [('mt-application-pdf','invoice-1142.pdf','88 KB','Mon 14:10','Downloads',True),('mt-application-pdf','invoice-1143.pdf','91 KB','Mon 14:12','Downloads',False),
        ('mt-application-pdf','telia-nov.pdf','64 KB','Tue 08:31','Downloads',False),('mt-application-pdf','ikea-order-5521.pdf','140 KB','12 Nov','Documents/Home',False),
        ('mt-application-pdf','electricity-oct.pdf','52 KB','4 Nov','Documents/Bills',False)]
tbl = '<table class="tbl"><tr><th style="width:30px"></th><th>Name</th><th>Size</th><th>Modified</th><th>Folder</th><th>Amount</th></tr>' + ''.join(
  f'<tr class="{"s" if r[5] else ""}"><td>{ic(r[0],22)}</td><td>{r[1]}</td><td>{r[2]}</td><td>{r[3]}</td><td>{r[4]}</td><td>{a}</td></tr>' for r, a in zip(rows, ['1 249 kr','310 kr','349 kr','2 980 kr','612 kr'])) + '</table>'
pdf_prev = '''<div style="height:200px;border-radius:8px;background:#fff;color:#222;padding:14px;font-size:9px;line-height:1.5;box-shadow:0 2px 10px rgba(0,0,0,.3)">
<div style="display:flex;justify-content:space-between"><b style="font-size:13px;color:#1a5fb4">Nordic Office AB</b><span>INVOICE 1142</span></div><div style="color:#666;margin-top:4px">Date 23 Nov 2026 · Due 7 Dec 2026</div>
<div style="margin-top:10px;border-top:1px solid #ddd;padding-top:6px">Ergonomic chair ........ 1 x 999 kr<br>Desk lamp ............. 1 x 250 kr</div><div style="margin-top:8px;text-align:right;font-size:11px"><b>Total 1 249 kr</b></div></div>'''
insp2 = f'''<div style="width:262px;flex:none;border-left:1px solid var(--hair);padding:14px;display:flex;flex-direction:column;gap:10px;background:var(--win-2)">{pdf_prev}
<div><div style="font-size:14px;font-weight:600">invoice-1142.pdf</div><div class="mu" style="font-size:11.5px">PDF · 2 pages · 88 KB</div></div>
<div style="border-radius:10px;padding:10px;background:linear-gradient(180deg,rgba(124,92,255,.14),rgba(124,92,255,.05));box-shadow:inset 0 0 0 1px rgba(124,92,255,.28)">
<div style="display:flex;align-items:center;gap:7px;font-size:11.5px;font-weight:600;color:#c4b2ff">{assistant_icon(16)}Invoice</div>
<div style="font-size:12px;display:grid;grid-template-columns:auto 1fr;gap:4px 10px;margin-top:7px"><span class="mu">From</span><span>Nordic Office AB</span><span class="mu">Amount</span><span>1 249 kr</span><span class="mu">Due</span><span>7 Dec · in 9 days</span></div>
<div style="display:flex;gap:6px;margin-top:9px;flex-wrap:wrap"><span class="chip" style="height:22px;font-size:11px">Remind me</span><span class="chip" style="height:22px;font-size:11px">Move to Taxes 2026</span></div></div></div>'''
files_big = f'''<div class="win" style="left:36px;top:22px;width:1208px;height:690px">{hb(ic("gen-system-file-manager",20),"Search results","Files")}
<div style="flex:1;display:flex;min-height:0">{sidebar("Home")}<div style="flex:1;display:flex;flex-direction:column;min-width:0">{toolbar(["Home"],"details","invoices from this month")}
<div style="display:flex;align-items:center;gap:6px;padding:10px 12px;font-size:12px;border-bottom:1px solid var(--hair)"><span class="mu">Understood as</span><span class="chip">{ic("mt-application-pdf",14)}PDF ×</span><span class="chip">Contains “invoice” ×</span><span class="chip">November 2026 ×</span><span class="chip" style="background:transparent">Everywhere in Home ×</span><span class="mu" style="margin-left:auto">5 found · total 5 500 kr</span></div>
<div style="flex:1;padding:6px 8px;overflow:hidden">{tbl}</div>
<div style="height:28px;display:flex;align-items:center;gap:12px;padding:0 12px;border-top:1px solid var(--hair);font-size:11.5px" class="m2">1 of 5 selected</div></div>{insp2}</div></div>'''
menu = f'''<div class="mat-strong" style="position:absolute;left:560px;top:250px;width:250px;border-radius:12px;padding:5px;box-shadow:var(--shadow);font-size:12.5px">
{"".join(f'<div style="display:flex;align-items:center;gap:10px;height:30px;padding:0 9px;border-radius:7px;{s}">{i}{t}<span style="margin-left:auto" class="mu">{k}</span></div>' for i,t,k,s in [(ic("gen-document-viewer",16),"Open with Viewer","",""),(ic("ac-edit-copy",16),"Copy","Ctrl C",""),(ic("ac-tag",16),"Tag","",""),(ic("ac-document-share",16),"Share","","")])}
<div style="height:1px;background:var(--hair-2);margin:4px 8px"></div>
{"".join(f'<div style="display:flex;align-items:center;gap:10px;height:30px;padding:0 9px;border-radius:7px;{s}">{assistant_icon(16)}{t}</div>' for t,s in [("Summarize",""),("Extract amounts to Budget.ods","background:var(--acc);color:#fff"),("Rename by date and sender","")])}
<div style="height:1px;background:var(--hair-2);margin:4px 8px"></div><div style="display:flex;align-items:center;gap:10px;height:30px;padding:0 9px;border-radius:7px;color:#ff8a94">{ic("ac-edit-delete",16)}Move to Trash<span style="margin-left:auto" class="mu">Del</span></div></div>'''
B['files'] = ('Files', 'Dolphin’s depth with Papirus icons: places, tags, split and details views, plus search you can type or say in plain words.',
  screen('<b>Search in plain words.</b> “invoices from this month” becomes filter chips you can edit; the inspector reads the PDF and offers next steps.', files_big + panel())
  + screen('<b>Right-click: normal actions first, AI actions grouped below.</b> Summaries, extracting numbers to a spreadsheet, smart renaming.', files_big.replace('class="tbl"','class="tbl" style="opacity:.92"') + menu + panel()))

# ---------- Launcher ----------
cats = [('Favourites', True), ('All applications', False), ('Office', False), ('Internet', False), ('Multimedia', False), ('Development', False), ('System', False), ('Help', False)]
cat_html = ''.join(f'<div style="height:34px;display:flex;align-items:center;padding:0 12px;border-radius:9px;font-size:13px;{"background:var(--acc-soft)" if on else ""}">{c}</div>' for c, on in cats)
fav = [('gen-system-file-manager','Files'),('gen-utilities-terminal','Terminal'),('gen-web-browser','Web'),('gen-accessories-text-editor','Editor'),('gen-multimedia-audio-player','Music'),('gen-multimedia-photo-viewer','Photos'),('gen-document-viewer','Viewer'),('gen-accessories-calculator','Calculator'),('gen-utilities-system-monitor','System Monitor'),('gen-preferences-system','Settings'),('gen-system-software-install','Store'),('gen-archive-manager','Archives'),('gen-multimedia-video-player','Video player')]
fav_html = ''.join(f'<div style="display:flex;flex-direction:column;align-items:center;gap:7px;padding:10px 4px;border-radius:12px;font-size:12px;{"background:var(--hover)" if i==1 else ""}">{ic(a,48)}{n}</div>' for i, (a, n) in enumerate(fav))
kick = f'''<div class="mat-strong" style="position:absolute;left:12px;bottom:76px;width:760px;height:560px;border-radius:20px;box-shadow:var(--shadow);display:flex;flex-direction:column;overflow:hidden">
<div style="display:flex;align-items:center;gap:12px;padding:16px">
<span style="width:40px;height:40px;border-radius:50%;background:linear-gradient(135deg,#3d9ef5,#8b5cf6);display:flex;align-items:center;justify-content:center;font-weight:600">U</span>
<div class="field" style="flex:1;height:40px;font-size:13.5px;border-radius:12px">{ic("ac-edit-find",16)}Search apps, files and settings, or ask<span style="margin-left:auto;display:flex;gap:6px;align-items:center"><span class="kbd">Super Space</span><span style="width:28px;height:28px;border-radius:9px;background:var(--hover);display:flex;align-items:center;justify-content:center">{u("u-mic",15)}</span></span></div></div>
<div style="display:flex;flex:1;min-height:0;border-top:1px solid var(--hair)"><div style="width:190px;padding:10px;border-right:1px solid var(--hair)">{cat_html}</div>
<div style="flex:1;padding:12px 14px;overflow:hidden"><div style="display:flex;align-items:center;gap:10px;padding:10px 12px;border-radius:12px;background:linear-gradient(90deg,rgba(124,92,255,.16),rgba(61,158,245,.08));box-shadow:inset 0 0 0 1px rgba(124,92,255,.25);font-size:12.5px;margin-bottom:12px">{assistant_icon(26)}<div><b style="font-weight:600">Continue where you left off</b><div class="m2" style="font-size:11.5px">Fix the failing test in api · Pay the Telia invoice</div></div><span class="btn" style="margin-left:auto;height:28px">Open</span></div>
<div style="display:grid;grid-template-columns:repeat(5,1fr);gap:2px">{fav_html}</div></div></div>
<div style="display:flex;align-items:center;gap:6px;padding:10px 14px;border-top:1px solid var(--hair);font-size:12.5px"><span class="m2">User</span><span style="flex:1"></span>
{"".join(f'<span class="btn ghost" style="height:30px;color:var(--t1)">{u(i,15)}{t}</span>' for i,t in [("u-lock","Lock"),("u-logout","Log out"),("u-moon","Sleep"),("u-restart","Restart"),("u-power","Shut down")])}</div></div>'''
row = lambda icon, t, right, sel=False, sub='': f'<div style="display:flex;align-items:center;gap:12px;height:40px;padding:0 10px;border-radius:10px;{"background:var(--acc-soft);box-shadow:inset 0 0 0 1px var(--acc-line)" if sel else ""}">{icon}<span style="font-size:13px">{t}</span><span class="mu" style="font-size:12px;margin-left:6px">{sub}</span><span class="mu" style="margin-left:auto;font-size:12px">{right}</span></div>'
hd = lambda t: f'<div style="font-size:11.5px;font-weight:600;color:var(--t3);padding:10px 10px 4px">{t}</div>'
answer = f'''<div style="margin:6px 2px;padding:14px;border-radius:14px;background:linear-gradient(180deg,rgba(124,92,255,.13),rgba(61,158,245,.06));box-shadow:inset 0 0 0 1px rgba(124,92,255,.28)">
<div style="display:flex;gap:8px;align-items:center;font-size:12px;font-weight:600;color:#c4b2ff">{assistant_icon(18)}Assistant<span class="mu" style="font-weight:400">· on this computer</span><span class="mu" style="margin-left:auto;font-weight:400;display:flex;gap:6px;align-items:center">{u("u-vol",14)}Read aloud</span></div>
<div style="font-size:13px;line-height:1.6;margin-top:8px">Trash holds 1.1 GB and the api build cache 2.4 GB. Clearing both frees 3.5 GB (system disk would be 72% free).</div>
<div style="margin-top:10px;padding:10px 12px;border-radius:12px;background:var(--win);display:flex;align-items:center;gap:10px;font-size:12.5px">{u("u-shield",18,"color:var(--warn)")}<div style="flex:1">Delete <b style="font-weight:600">~/projects/api/target</b> and empty Trash?<div class="mu" style="font-size:11.5px">The build cache can be rebuilt; Trash can’t be recovered.</div></div><span class="btn ghost" style="height:28px">Deny</span><span class="btn out" style="height:28px">Always</span><span class="btn pri" style="height:28px">Allow once</span></div></div>'''
cmd = f'''<div style="position:absolute;inset:0;background:rgba(4,6,14,.32)"></div>
<div class="mat-strong" style="position:absolute;left:50%;top:70px;transform:translateX(-50%);width:660px;border-radius:22px;box-shadow:var(--shadow);overflow:hidden">
<div style="display:flex;align-items:center;gap:12px;height:58px;padding:0 18px;font-size:17px">{ic("ac-edit-find",18)}<span>free up disk space</span><span style="display:inline-block;width:2px;height:20px;background:var(--acc);margin-left:-8px"></span><span style="margin-left:auto;width:32px;height:32px;border-radius:10px;background:var(--hover);display:flex;align-items:center;justify-content:center">{u("u-mic",17)}</span></div>
<div style="background:var(--win);border-top:1px solid var(--hair);padding:4px 8px 8px">{hd("Top hit")}{row(ic("st-preferences-system-power",26),"Storage","Settings","",True) if False else row(ic("pl-drive",26),"Storage","Settings",True,"System › Storage")}
{hd("Files")}{row(ic("pl-user-trash-full",26),"Trash","1.1 GB")}{row(ic("pl-folder-blue",26),"target","2.4 GB",False,"~/projects/api")}{hd("Ask")}{answer}</div>
<div style="display:flex;gap:16px;padding:10px 16px;border-top:1px solid var(--hair);font-size:11.5px" class="m2"><span><span class="kbd">↵</span> Open</span><span><span class="kbd">Tab</span> Ask</span><span><span class="kbd">Hold Space</span> Speak</span><span style="margin-left:auto"><span class="kbd">Esc</span> Close</span></div></div>'''
B['launcher'] = ('Launcher', 'A Kickoff-style app menu with your day in it, and a command bar that finds and answers.',
  screen('<b>App menu</b> (click the spark). Search or speak at the top, categories on the left, a “continue” card from the assistant, and power at the bottom.', kick + panel())
  + screen('<b>Command bar</b> (Super+Space). Results first, then the answer, with a clear permission step before anything is deleted.', cmd + panel()))

# ---------- Settings: AI and voice ----------
navs = [('st-preferences-system-network','Network'),('st-preferences-system-bluetooth','Bluetooth'),('st-preferences-desktop-display','Displays'),('st-preferences-desktop-sound','Sound'),('st-preferences-desktop-theme','Appearance'),('st-preferences-desktop-wallpaper','Wallpaper'),('st-preferences-desktop','Panel and desktop'),(None,'AI and voice'),('st-preferences-system-notifications','Notifications'),('st-preferences-desktop-keyboard','Keyboard'),('st-preferences-desktop-accessibility','Accessibility'),('st-preferences-system-privacy','Privacy'),('st-preferences-system-users','Users'),('st-system-software-update','Updates')]
nav_html = ''.join(f'<div style="display:flex;align-items:center;gap:10px;height:32px;padding:0 8px;border-radius:8px;font-size:12.5px;{"background:var(--acc-soft)" if n=="AI and voice" else ""}">{ic(i,22) if i else assistant_icon(22)}{n}</div>' for i, n in navs)
def grp(rows, title=''):
    t = f'<div style="font-size:12.5px;font-weight:600;margin:18px 2px 8px">{title}</div>' if title else ''
    return t + '<div style="background:var(--win-2);border-radius:12px">' + ''.join(f'<div style="display:flex;align-items:center;justify-content:space-between;min-height:48px;padding:8px 14px;{"border-top:1px solid var(--hair)" if i else ""}"><div style="font-size:13px">{a}{("<div class=mu style=font-size:11.5px;margin-top:2px>"+s+"</div>") if s else ""}</div>{b}</div>' for i,(a,s,b) in enumerate(rows)) + '</div>'
seg = lambda o, on: '<div class="seg2">' + ''.join(f'<span class="ib {"on" if x==on else ""}" style="width:auto;padding:0 12px;font-size:12px">{x}</span>' for x in o) + '</div>'
dd = lambda t: f'<span class="btn out" style="height:30px">{t}{u("u-down",14)}</span>'
prov = lambda t, s, on, badge='': f'<div style="flex:1;padding:12px;border-radius:12px;background:var(--win-2);{"box-shadow:0 0 0 2px var(--acc)" if on else "box-shadow:inset 0 0 0 1px var(--hair)"}"><div style="display:flex;justify-content:space-between;align-items:center"><b style="font-size:13px;font-weight:600">{t}</b>{u("u-check",16,"color:var(--acc)") if on else ""}</div><div class="mu" style="font-size:11.5px;margin-top:4px;line-height:1.4">{s}</div>{badge}</div>'
ai_page = f'''<div class="win" style="left:90px;top:22px;width:1100px;height:692px">{hb(ic("gen-preferences-system",20),"AI and voice","Settings")}
<div style="flex:1;display:flex;min-height:0"><div style="width:230px;background:var(--win-2);border-right:1px solid var(--hair);padding:10px 8px"><div class="field" style="margin-bottom:8px">{ic("ac-edit-find",15)}Search or describe a setting</div>{nav_html}</div>
<div style="flex:1;padding:18px 26px;overflow:hidden">
<div style="font-size:12.5px;font-weight:600;margin:0 2px 8px">Assistant runs on</div>
<div style="display:flex;gap:10px">{prov("This computer","Local model via LM Studio on your network. Private, works offline.",True,'<span class="chip" style="height:20px;font-size:10.5px;margin-top:8px;background:rgba(47,191,113,.15);box-shadow:inset 0 0 0 1px rgba(47,191,113,.45)">Nothing leaves your network</span>')}{prov("Claude","Anthropic. Best for long tasks and code. Needs an API key.",False)}{prov("OpenAI and others","OpenAI, Gemini, OpenRouter, Groq or any compatible server.",False)}</div>
{grp([("Model","",dd("qwen3-14b · LM Studio @ 192.168.1.20")),("Use cloud for hard questions","Ask before sending anything online",'<span class="sw off"></span>')])}
{grp([("Wake word","Say “Hey Iskra” to start talking",'<span class="sw"></span>'),("Push to talk","Hold the key and speak; release to stop",seg(["Super","Right Alt","Off"],"Super")),("Speech recognition","Whisper small · on this computer",dd("English")),("Read answers aloud","",'<span class="sw"></span>'),("Voice","",f'<span style="display:flex;gap:8px;align-items:center">{dd("Aria · calm")}<span class="btn" style="height:30px">{u("u-play",13)}Test</span></span>')],"Voice")}
{grp([("Files","Read, summarize, move and rename",seg(["Ask","Allow","Off"],"Ask")),("Terminal","Suggest commands and fixes",seg(["Suggest","Run","Off"],"Suggest")),("Settings","Change settings for you",seg(["Ask","Allow","Off"],"Ask")),("Reminders and calendar","Read and add events",seg(["Ask","Allow","Off"],"Ask"))],"What the assistant may do")}
</div></div></div>'''
B['settings'] = ('Settings', 'System settings with real category icons; the AI and voice page shows where the assistant runs and exactly what it may do.',
  screen('<b>AI and voice.</b> Choose local or cloud, the model, wake word and push-to-talk, speech and voice, and per-area permissions.', ai_page + panel(running=('gen-preferences-system',), active='gen-preferences-system')))

# ---------- Login ----------
sp = ''.join(f'<circle cx="{32+23*math.cos(a*.52):.1f}" cy="{32+23*math.sin(a*.52):.1f}" r="{.9+(a%3)*.35:.1f}" fill="#fff" opacity="{.3+(a%4)*.16:.2f}"/>' for a in range(12))
login = f'''<div style="position:absolute;inset:0;backdrop-filter:blur(30px) brightness(.55) saturate(1.2);-webkit-backdrop-filter:blur(30px) brightness(.55) saturate(1.2)"></div>
<div style="position:absolute;top:22px;left:28px;font-size:13px;font-weight:600;color:#fff">Iskra</div>
<div class="mat" style="position:absolute;top:18px;right:24px;height:32px;border-radius:16px;display:flex;align-items:center;gap:12px;padding:0 14px;font-size:12px;color:#fff">EN{ic("tr-network-wireless-signal-excellent",16)}{ic("tr-battery-080",16)}</div>
<div style="position:absolute;left:0;right:0;top:118px;display:flex;flex-direction:column;align-items:center;color:#fff">
<svg width="64" height="64" viewBox="0 0 64 64"><defs><radialGradient id="h2"><stop offset="0" stop-color="#a8d4ff" stop-opacity=".55"/><stop offset="1" stop-color="#a8d4ff" stop-opacity="0"/></radialGradient></defs><circle cx="32" cy="32" r="30" fill="url(#h2)"/><path d="M32 14c1.4 10.2 6.1 14.6 16 18-9.9 3.4-14.6 7.8-16 18-1.4-10.2-6.1-14.6-16-18 9.9-3.4 14.6-7.8 16-18z" fill="#fff"/>{sp}</svg>
<div style="font:200 92px Inter,system-ui,sans-serif;letter-spacing:-.045em;line-height:1;margin-top:10px;font-feature-settings:'tnum'">18:40</div>
<div style="font-size:15px;opacity:.72;margin-top:10px">Saturday, 28 November</div>
<div class="mat" style="margin-top:34px;width:300px;border-radius:24px;padding:22px;display:flex;flex-direction:column;align-items:center">
<span style="width:64px;height:64px;border-radius:50%;background:linear-gradient(135deg,#3d9ef5,#8b5cf6);display:flex;align-items:center;justify-content:center;font-size:24px;font-weight:600;box-shadow:0 0 0 3px rgba(255,255,255,.18)">U</span>
<div style="font-size:16px;font-weight:600;margin-top:12px">User</div>
<div style="margin-top:16px;width:100%;height:42px;border-radius:21px;background:rgba(0,0,0,.3);box-shadow:inset 0 0 0 1.5px rgba(61,158,245,.7);display:flex;align-items:center;padding:0 5px 0 18px;gap:10px"><span style="flex:1;font-size:15px;letter-spacing:4px">••••••</span><span style="width:32px;height:32px;border-radius:50%;background:var(--acc);display:flex;align-items:center;justify-content:center">{u("u-right",18)}</span></div>
<div style="font-size:11.5px;opacity:.6;margin-top:12px">Caps Lock is off · Switch user</div></div></div>
<div style="position:absolute;bottom:30px;left:0;right:0;display:flex;justify-content:center;gap:10px">{"".join(f'<span class="mat" style="height:36px;border-radius:18px;display:flex;align-items:center;gap:8px;padding:0 16px;font-size:12.5px;color:#fff">{u(i,16)}{t}</span>' for i,t in [("u-moon","Sleep"),("u-restart","Restart"),("u-power","Shut down")])}</div>'''
B['login'] = ('Login', 'The desktop’s wallpaper, blurred; breathing spark, thin clock, one glass card. No assistant before you unlock.', screen('<b>Login.</b> Unlocking melts the blur away so the desktop appears in place. The assistant and voice stay off until you are signed in.', login))

# ---------- Boot splash (animated, loops) ----------
parts = ''.join(f'<i style="--a:{a*30}deg;--r:{20+(a*7)%12}px;--d:{2.6+(a%5)*.5:.1f}s;--s:{2+(a%3)}px;animation-delay:-{a*.4:.1f}s"></i>' for a in range(12))
boot_css = '''<style>
.bt{position:absolute;inset:0;background:#000;overflow:hidden}
.bt .wall{position:absolute;inset:0;background:url(data:image/jpeg;base64,__WP__) center/cover;filter:blur(26px) brightness(.5) saturate(1.2);transform:scale(1.08);opacity:0;animation:wall 9s infinite}
.bt .sp{position:absolute;left:50%;top:50%;width:104px;height:104px;margin:-52px 0 0 -52px;animation:rise 9s infinite}
.bt .halo{position:absolute;inset:0;border-radius:50%;background:radial-gradient(circle,rgba(160,205,255,.55),rgba(160,205,255,0) 65%);animation:breathe 4s ease-in-out infinite}
.bt .star{position:absolute;left:50%;top:50%;width:40px;height:40px;margin:-20px 0 0 -20px;animation:breathe 4s ease-in-out infinite}
.bt .core{position:absolute;left:50%;top:50%;width:7px;height:7px;margin:-3.5px 0 0 -3.5px;border-radius:50%;background:#fff;box-shadow:0 0 12px #fff}
.bt .orb i{position:absolute;left:50%;top:50%;width:var(--s);height:var(--s);margin:-1px;border-radius:50%;background:#fff;animation:orbit var(--d) linear infinite,tw 1.7s ease-in-out infinite}
.bt .ui{position:absolute;left:0;right:0;top:300px;display:flex;flex-direction:column;align-items:center;color:#fff;opacity:0;animation:ui 9s infinite}
@keyframes breathe{0%,100%{transform:scale(.86);opacity:.8}50%{transform:scale(1.08);opacity:1}}
@keyframes orbit{from{transform:rotate(var(--a)) translateX(var(--r))}to{transform:rotate(calc(var(--a) + 360deg)) translateX(var(--r))}}
@keyframes tw{0%,100%{opacity:.25}50%{opacity:.95}}
@keyframes wall{0%,45%{opacity:0}62%,92%{opacity:1}100%{opacity:0}}
@keyframes rise{0%,45%{transform:translateY(0)}62%,92%{transform:translateY(-200px) scale(.62)}100%{transform:translateY(0)}}
@keyframes ui{0%,58%{opacity:0;transform:translateY(8px)}68%,92%{opacity:1;transform:none}100%{opacity:0}}
.bt .lbl{position:absolute;bottom:18px;left:0;right:0;text-align:center;font-size:12px;color:rgba(255,255,255,.35);letter-spacing:.04em}
.bt .lbl span{animation:lb 9s infinite;opacity:0;position:absolute;left:0;right:0}
.bt .lbl .a{animation-name:la}.bt .lbl .b{animation-name:lb}
@keyframes la{0%,44%{opacity:1}48%,100%{opacity:0}}
@keyframes lb{0%,48%{opacity:0}54%,92%{opacity:1}100%{opacity:0}}
</style>'''.replace('__WP__', WP)
boot = boot_css + f'''<div class="bt"><div class="wall"></div>
<div class="sp"><div class="halo"></div><svg class="star" viewBox="0 0 24 24"><path d="M12 1.5c.8 6 3.6 8.8 9.5 10.5-5.9 1.7-8.7 4.5-9.5 10.5-.8-6-3.6-8.8-9.5-10.5 5.9-1.7 8.7-4.5 9.5-10.5z" fill="#fff"/></svg><div class="core"></div><div class="orb">{parts}</div></div>
<div class="ui"><div style="font:200 92px Inter,system-ui,sans-serif;letter-spacing:-.045em;line-height:1;font-feature-settings:'tnum'">18:40</div><div style="font-size:15px;opacity:.72;margin-top:10px">Saturday, 28 November</div>
<div class="mat" style="margin-top:34px;width:300px;border-radius:24px;padding:22px;display:flex;flex-direction:column;align-items:center"><span style="width:64px;height:64px;border-radius:50%;background:linear-gradient(135deg,#3d9ef5,#8b5cf6);display:flex;align-items:center;justify-content:center;font-size:24px;font-weight:600">U</span><div style="font-size:16px;font-weight:600;margin-top:12px">User</div><div style="margin-top:16px;width:100%;height:42px;border-radius:21px;background:rgba(0,0,0,.3);box-shadow:inset 0 0 0 1.5px rgba(61,158,245,.7)"></div></div></div>
<div class="lbl"><span class="a">Starting Iskra</span><span class="b">Welcome</span></div></div>'''
B['boot'] = ('Boot splash', 'From power-on to login: black, one breathing spark, then the desktop wallpaper fades in and the spark rises above the clock. Loops every 9 s.',
  screen('<b>Boot splash</b> (animated). No logos, no progress bars, no text scrolling by. Esc during boot shows the log.', boot))

# ---------- Rust app suite ----------
ST = {'today': ('Runs today', '#2fbf71'), 'fork': ('Fork + Iskra features', '#3d9ef5'), 'new': ('New app', '#8b5cf6'), 'later': ('Research', '#f5a524')}
suite = [
 ('gen-system-file-manager', 'Files', 'Dolphin-style split view, tabs, inspector, plain-language search', 'fork of cosmic-files · libcosmic / iced', 'fork'),
 ('gen-utilities-terminal', 'Terminal', 'Tabs, splits, inline AI help and command suggestions', 'cosmic-term · alacritty_terminal', 'fork'),
 ('gen-accessories-text-editor', 'Editor', 'Code and notes, Rewrite / Translate on selection', 'cosmic-edit · cosmic-text', 'today'),
 ('gen-preferences-system', 'Settings', 'Appearance, panel, AI and voice, permissions', 'new · libcosmic', 'new'),
 ('gen-system-software-install', 'Store', 'Install and update Iskra packages', 'new · pkgutils (Rust)', 'new'),
 ('pl-drive', 'Installer', 'Four questions, about a minute to install; x86_64 and ARM64', 'new UI · Redox installer (Rust)', 'new'),
 ('gen-utilities-system-monitor', 'Monitor', 'Processes, CPU, memory, disk', 'cosmic-monitor', 'today'),
 ('gen-multimedia-photo-viewer', 'Photos', 'Viewer and library with thumbnails', 'new · image crate', 'new'),
 ('gen-multimedia-audio-player', 'Music', 'Library and player', 'new · symphonia decoders, Redox audiod', 'new'),
 ('gen-document-viewer', 'Viewer', 'PDF and Markdown viewer', 'new · pdf-rs / hayro (pure Rust PDF)', 'later'),
 ('gen-web-browser', 'Web', 'Readable web pages and docs', 'Blitz (Rust HTML/CSS) · no JavaScript yet', 'later'),
 ('gen-accessories-calculator', 'Calculator', 'Simple and scientific', 'new · libcosmic', 'new'),
 ('gen-archive-manager', 'Archives', 'Open and create zip and tar', 'new · zip, tar crates', 'new'),
]
cards = ''.join(f'''<div style="background:var(--win-2);border-radius:14px;padding:14px;display:flex;gap:12px;box-shadow:inset 0 0 0 1px var(--hair)">{ic(i,44)}
<div style="min-width:0"><div style="display:flex;align-items:center;gap:8px"><b style="font-size:14px;font-weight:600">{n}</b><span style="font-size:10.5px;padding:2px 8px;border-radius:9px;background:{ST[s][1]}26;color:{ST[s][1]}">{ST[s][0]}</span></div>
<div class="m2" style="font-size:12px;margin-top:3px;line-height:1.4">{d}</div><div class="mu" style="font-size:11px;margin-top:5px;font-family:'JetBrains Mono',ui-monospace,monospace">{b}</div></div></div>''' for i, n, d, b, s in suite)
shell = ''.join(f'<div style="flex:1;background:var(--win-2);border-radius:12px;padding:12px;box-shadow:inset 0 0 0 1px var(--hair)"><div style="display:flex;align-items:center;gap:8px">{x}<b style="font-size:13px;font-weight:600">{n}</b></div><div class="mu" style="font-size:11.5px;margin-top:4px">{d}</div></div>' for x, n, d in [
 (assistant_icon(22), 'Assistant', 'iskra-assist daemon · ureq + rustls · candle Whisper (speech)'),
 (u('spark', 20), 'Panel and command bar', 'iskra-panel · orbclient · runs today'),
 (u('u-lock', 20), 'Login and boot splash', 'iskra-greeter, patched fbbootlogd · runs today')])
layers = ''.join(f'<span style="flex:1;text-align:center;padding:10px 6px;border-radius:10px;background:var(--win-3);font-size:12px;box-shadow:inset 0 0 0 1px var(--hair)"><b style="font-weight:600;display:block">{a}</b><span class="mu" style="font-size:11px">{b}</span></span>' for a, b in [
 ('Kernel', 'Redox microkernel'), ('libc', 'relibc'), ('Drivers', 'Rust daemons'), ('Display', 'Orbital'), ('Shell', 'ion'), ('Core tools', 'uutils, extrautils'), ('Packages', 'pkgutils')])
apps_body = f'''<div class="cap"><b>All apps are Rust.</b> Built on what already runs on Redox (COSMIC apps, Orbital), with new Iskra apps where nothing exists. No C or C++ apps in the default image.</div>
<div style="max-width:1280px;margin:0 auto;background:#0f1117;border-radius:16px;padding:22px;color:var(--t1);border:1px solid #1e222d">
<div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(min(300px,100%),1fr));gap:12px">{cards}</div>
<div style="font-size:12.5px;font-weight:600;margin:22px 2px 10px">Desktop shell</div><div style="display:flex;flex-wrap:wrap;gap:12px">{shell}</div>
<div style="font-size:12.5px;font-weight:600;margin:22px 2px 10px">Underneath, also Rust</div><div style="display:flex;flex-wrap:wrap;gap:8px">{layers}</div>
<div class="mu" style="font-size:11.5px;margin-top:16px;line-height:1.6">Removed from the default image: Firefox, WebKitGTK, NetSurf, bash, curl, git, jq, libstdc++ (C/C++). The <code>ai</code> command is rewritten in Rust. Fonts and icons are data (Inter: OFL, Papirus: GPL-3).</div></div>'''
B['apps'] = ('Apps', 'The Rust-only app suite: what each app is built on and how far along it is.', apps_body)

# ---------- Installer ----------
def spark_small(s=40):
    return f'<svg width="{s}" height="{s}" viewBox="0 0 64 64"><defs><radialGradient id="hi{s}"><stop offset="0" stop-color="#a8d4ff" stop-opacity=".55"/><stop offset="1" stop-color="#a8d4ff" stop-opacity="0"/></radialGradient></defs><circle cx="32" cy="32" r="30" fill="url(#hi{s})"/><path d="M32 14c1.4 10.2 6.1 14.6 16 18-9.9 3.4-14.6 7.8-16 18-1.4-10.2-6.1-14.6-16-18 9.9-3.4 14.6-7.8 16-18z" fill="#fff"/></svg>'

def inst(step, title, sub, body, primary='Continue', back=True, wide=520):
    dots = ''.join(f'<span style="width:{22 if i == step else 7}px;height:7px;border-radius:4px;background:{"#fff" if i <= step else "rgba(255,255,255,.3)"}"></span>' for i in range(1, 5)) if step else ''
    steps = f'<div class="mat" style="position:absolute;top:18px;right:24px;height:32px;border-radius:16px;display:flex;align-items:center;gap:6px;padding:0 14px;font-size:12px;color:#fff">{dots}<span style="margin-left:8px;opacity:.8">{step} of 4</span></div>' if step else ''
    buttons = f'''<div style="display:flex;align-items:center;margin-top:24px">{'<span class="btn ghost" style="color:#fff">' + u("u-left",15) + 'Back</span>' if back else ''}<span style="flex:1"></span>
<span class="btn pri" style="height:38px;padding:0 20px;font-size:13px">{primary}<span class="kbd" style="background:rgba(255,255,255,.2);color:#fff">↵</span></span></div>''' if primary else ''
    return f'''<div style="position:absolute;inset:0;backdrop-filter:blur(30px) brightness(.5) saturate(1.2);-webkit-backdrop-filter:blur(30px) brightness(.5) saturate(1.2)"></div>
<div style="position:absolute;top:22px;left:28px;font-size:13px;font-weight:600;color:#fff;display:flex;align-items:center;gap:8px">{u("spark",16)}Iskra installer</div>{steps}
<div style="position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);width:{wide}px;color:#fff">
<div class="mat" style="border-radius:26px;padding:30px 32px">{spark_small(40)}
<div style="font:600 26px Inter,system-ui,sans-serif;letter-spacing:-.02em;margin-top:10px">{title}</div>
<div style="font-size:13.5px;opacity:.72;margin-top:6px;line-height:1.5">{sub}</div>
<div style="margin-top:22px">{body}</div>{buttons}</div></div>'''

field = lambda label, val, hint='', focus=False, mono=False: f'''<div style="margin-bottom:14px"><div style="font-size:12px;opacity:.75;margin-bottom:6px">{label}</div>
<div style="height:42px;border-radius:12px;background:rgba(0,0,0,.32);display:flex;align-items:center;padding:0 14px;font-size:14px;{"box-shadow:inset 0 0 0 1.5px rgba(61,158,245,.8)" if focus else "box-shadow:inset 0 0 0 1px rgba(255,255,255,.12)"};{"letter-spacing:3px" if mono else ""}">{val}</div>
{f'<div style="font-size:11.5px;opacity:.6;margin-top:5px">{hint}</div>' if hint else ''}</div>'''
langs = ''.join(f'<div style="height:36px;display:flex;align-items:center;gap:10px;padding:0 12px;border-radius:10px;font-size:13.5px;{"background:rgba(61,158,245,.28);box-shadow:inset 0 0 0 1px rgba(61,158,245,.6)" if on else ""}">{n}<span style="margin-left:auto;opacity:.55;font-size:12px">{d}</span>{u("u-check",16) if on else ""}</div>' for n, d, on in [('English (United States)', 'Detected', True), ('Polski', '', False), ('Deutsch', '', False), ('Español', '', False), ('Français', '', False)])
q1 = inst(1, 'Language and keyboard', 'Iskra picked these from your computer. Change them if they’re wrong.',
  f'''<div style="display:grid;grid-template-columns:1fr 1fr;gap:16px"><div><div style="font-size:12px;opacity:.75;margin-bottom:6px">Language</div>
<div style="height:38px;border-radius:12px;background:rgba(0,0,0,.32);display:flex;align-items:center;gap:8px;padding:0 12px;font-size:13px;opacity:.85;margin-bottom:6px">{u("u-search",15)}Search languages</div>{langs}</div>
<div>{field("Keyboard layout","English (US)<span style='margin-left:auto;opacity:.6'>"+u("u-down",14)+"</span>")}{field("Try your keyboard","Zażółć gęślą jaźń<span style='display:inline-block;width:2px;height:18px;background:#3d9ef5;margin-left:2px'></span>","Type anything to check the layout.",True)}</div></div>''', back=False, wide=640)
q2 = inst(2, 'Who are you?', 'This is how you’ll appear on the login screen.',
  field('Full name', 'Alex Morgan<span style="display:inline-block;width:2px;height:18px;background:#3d9ef5;margin-left:2px"></span>', focus=True)
  + f'<div style="display:grid;grid-template-columns:1fr 1fr;gap:14px">{field("Username","alex","Suggested from your name")}{field("Computer name","alex-iskra","How it shows on your network")}</div>')
q3 = inst(3, 'Choose a password', 'You’ll use it to log in. It also encrypts your disk, so nobody can read your files without it.',
  field('Password', '•••••••••••••<span style="margin-left:auto;opacity:.6;letter-spacing:0">' + u('u-eye',17) + '</span>', '', True, True)
  + '<div style="display:flex;gap:5px;margin:-6px 0 6px">' + ''.join(f'<span style="flex:1;height:4px;border-radius:2px;background:{c}"></span>' for c in ['#2fbf71', '#2fbf71', '#2fbf71', 'rgba(255,255,255,.2)']) + '</div><div style="font-size:11.5px;color:#7ee2a8;margin-bottom:14px">Strong password</div>'
  + field('Confirm password', '•••••••••••••<span style="margin-left:auto;color:#7ee2a8;letter-spacing:0">' + u('u-check',17) + '</span>', '', False, True)
  + '<div style="font-size:12px;opacity:.65;line-height:1.5">If you forget it, your files can’t be recovered. Write it down somewhere safe.</div>')
disk = lambda name, sub, size, on, dis=False: f'''<div style="display:flex;align-items:center;gap:14px;padding:14px;border-radius:14px;margin-bottom:10px;{"background:rgba(61,158,245,.22);box-shadow:inset 0 0 0 1.5px rgba(61,158,245,.75)" if on else "background:rgba(0,0,0,.25);box-shadow:inset 0 0 0 1px rgba(255,255,255,.1)"};{"opacity:.45" if dis else ""}">{ic("pl-drive",40)}
<div style="flex:1"><div style="font-size:14px;font-weight:600">{name}</div><div style="font-size:12px;opacity:.7">{sub}</div></div><div style="font-size:13px;opacity:.85">{size}</div>{u("u-check",18) if on else ""}</div>'''
q4 = inst(4, 'Where should Iskra go?', 'Pick the disk to install on.',
  disk('Samsung 980 NVMe', 'Has Windows 11 · 412 GB used', '512 GB', True) + disk('USB stick', 'This installer', '32 GB', False, True)
  + f'''<div style="display:flex;gap:12px;align-items:flex-start;padding:12px 14px;border-radius:12px;background:rgba(239,75,92,.16);box-shadow:inset 0 0 0 1px rgba(239,75,92,.5);margin-top:6px">{u("u-shield",18,"color:#ff8a94;margin-top:1px")}<div style="font-size:12.5px;line-height:1.5"><b style="font-weight:600">Everything on Samsung 980 NVMe will be erased</b>, including Windows 11 and its files. This can’t be undone.</div></div>''',
  primary='Erase and install')
q4 = q4.replace('<span class="btn pri" style="height:38px;padding:0 20px;font-size:13px">Erase and install', '<span class="btn" style="height:38px;padding:0 20px;font-size:13px;background:#e5484d;color:#fff">Erase and install')
stp = lambda t, sub, st: f'''<div style="display:flex;align-items:center;gap:12px;height:40px">{u("u-check",16,"color:#7ee2a8") if st=="done" else (f'<span style="width:16px;height:16px;border-radius:50%;border:2px solid #3d9ef5;border-right-color:transparent"></span>' if st=="now" else '<span style="width:16px;height:16px;border-radius:50%;border:1.5px solid rgba(255,255,255,.3)"></span>')}
<span style="font-size:13.5px;{"opacity:.55" if st=="todo" else ""}">{t}</span><span style="margin-left:auto;font-size:12px;opacity:.6">{sub}</span></div>'''
prog = inst(0, 'Installing Iskra', 'This takes about a minute. You can watch, or get a coffee.',
  '''<div style="height:8px;border-radius:4px;background:rgba(255,255,255,.15);overflow:hidden"><div style="width:64%;height:8px;border-radius:4px;background:linear-gradient(90deg,#3d9ef5,#8b5cf6)"></div></div>
<div style="display:flex;justify-content:space-between;font-size:12px;opacity:.7;margin:8px 0 14px"><span>64%</span><span>about 35 seconds left</span></div>'''
  + stp('Preparing Samsung 980 NVMe', '2 s', 'done') + stp('Encrypting the disk', '1 s', 'done') + stp('Copying Iskra', '1.9 GB at 1.2 GB/s', 'now')
  + stp('Setting up Alex', '', 'todo') + stp('Installing the bootloader', '', 'todo'), primary=None)
done = inst(0, 'Iskra is ready', 'Installed in 58 seconds. Remove the USB stick, then restart. You’ll set up apps, theme and AI on first login.',
  f'''<div style="display:flex;align-items:center;gap:14px;padding:14px;border-radius:14px;background:rgba(0,0,0,.25)"><span style="width:44px;height:44px;border-radius:50%;background:linear-gradient(135deg,#3d9ef5,#8b5cf6);display:flex;align-items:center;justify-content:center;font-weight:600;font-size:17px">A</span>
<div><div style="font-size:14px;font-weight:600">Alex Morgan</div><div style="font-size:12px;opacity:.7">alex · alex-iskra · English (US)</div></div><span style="margin-left:auto;font-size:12px;color:#7ee2a8;display:flex;gap:6px;align-items:center">{u("u-lock",14)}Disk encrypted</span></div>''',
  primary='Restart now', back=False)
B['installer'] = ('Installer', 'Four questions, then about a minute of copying. Same look as the login screen; same installer on x86_64 and ARM64.',
  screen('<b>1 · Language and keyboard.</b> Detected and pre-selected; a field to try the layout.', q1)
  + screen('<b>2 · Who are you.</b> Username and computer name are suggested from the name.', q2)
  + screen('<b>3 · Password.</b> One password for login and disk encryption, with a strength meter.', q3)
  + screen('<b>4 · Where to install.</b> The only red button in Iskra: it says exactly what will be erased.', q4)
  + screen('<b>Installing.</b> A prebuilt image is written straight to the disk; real steps, real progress.', prog)
  + screen('<b>Done.</b> A summary of what was set up; everything else happens on first login.', done))
