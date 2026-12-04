#!/usr/bin/env python3
"""Drive an Iskra QEMU VM over QMP: absolute pointer (usb-tablet), keys, screenshots.

Usage: desk.py OUTDIR step...   (QEMU command line from $DESK_QEMU)
Steps: wait:<serial text>  sleep:<s>  shot:<name>  click:<x>,<y>  rclick:<x>,<y>
       move:<x>,<y>  drag:<x1>,<y1>,<x2>,<y2>  key:<qcode>[+<qcode>...]  type:<text>
       serial:<text>   type on the serial console (\n = Enter), e.g. log in as root there
       rec:on / rec:off   save a screenshot every DESK_REC_S seconds (default 0.5) into
                          OUTDIR/frames/, for a video: ffmpeg -framerate 2 -i frames/%05d.png ...
Coordinates are screen pixels (DESK_W x DESK_H, default 1280x800).
"""
import json, os, socket, subprocess, sys, threading, time

out = os.path.abspath(sys.argv[1]); os.makedirs(out, exist_ok=True)
W, H = int(os.environ.get("DESK_W", 1280)), int(os.environ.get("DESK_H", 800))
sock = os.path.join(out, "qmp.sock")
serial = os.path.join(out, "serial.log")
ssock = os.path.join(out, "serial.sock")
for f in (sock, serial, ssock):
    if os.path.exists(f): os.remove(f)
cmd = os.environ["DESK_QEMU"] + f"{"" if os.environ.get("DESK_NOSNAP") else " -snapshot"} -display none {"" if os.environ.get("DESK_REL") else "-device usb-tablet"} -qmp unix:{sock},server=on,wait=off -chardev socket,id=ser0,path={ssock},server=on,wait=off,logfile={serial} -serial chardev:ser0 -monitor none"
qemu = subprocess.Popen(cmd, shell=True, start_new_session=True, stdout=open(os.path.join(out, "qemu.log"), "w"), stderr=subprocess.STDOUT)

def connect():
    for _ in range(100):
        try:
            s = socket.socket(socket.AF_UNIX); s.connect(sock); return s
        except OSError: time.sleep(0.2)
    raise SystemExit("no QMP socket")
q = connect(); qf = q.makefile("rw")
qlock = threading.Lock()  # the recorder thread shares the QMP connection
def qmp(cmd, **args):
    with qlock:
        qf.write(json.dumps({"execute": cmd, "arguments": args} if args else {"execute": cmd}) + "\n"); qf.flush()
        while True:
            r = json.loads(qf.readline())
            if "return" in r or "error" in r:
                if "error" in r: print("QMP error", r, flush=True)
                return r
json.loads(qf.readline()); qmp("qmp_capabilities")

# Serial console: QEMU logs it to serial.log; this connection is for typing (and is drained).
ser = socket.socket(socket.AF_UNIX)
for _ in range(100):
    try: ser.connect(ssock); break
    except OSError: time.sleep(0.2)
def drain():
    try:
        while ser.recv(4096): pass
    except OSError: pass
threading.Thread(target=drain, daemon=True).start()
def serial_type(t):
    for c in t.replace("\\n", "\r").encode():
        ser.send(bytes([c])); time.sleep(0.02)

rec = {"on": False, "n": 0}
def recorder():
    frames = os.path.join(out, "frames"); os.makedirs(frames, exist_ok=True)
    period = float(os.environ.get("DESK_REC_S", 0.5))
    while True:
        t = time.time()
        if rec["on"]:
            png = os.path.join(frames, "%05d.png" % rec["n"]); rec["n"] += 1
            qmp("screendump", filename=png, format="png")
        time.sleep(max(0.05, period - (time.time() - t)))
threading.Thread(target=recorder, daemon=True).start()

def ev(*events): qmp("input-send-event", events=list(events))
def rel(dx, dy):
    # PS/2 packets carry at most ±255; send big moves in pieces.
    while dx or dy:
        sx, sy = max(-100, min(100, dx)), max(-100, min(100, dy))
        ev({"type": "rel", "data": {"axis": "x", "value": sx}}, {"type": "rel", "data": {"axis": "y", "value": sy}})
        dx, dy = dx - sx, dy - sy
        time.sleep(0.02)
def abs_move(x, y):
    if os.environ.get("DESK_REL"):
        rel(-3000, -3000); time.sleep(0.2); rel(x, y)  # into the corner, then exactly there
        return
    ev({"type": "abs", "data": {"axis": "x", "value": int(x * 32767 / (W - 1))}},
       {"type": "abs", "data": {"axis": "y", "value": int(y * 32767 / (H - 1))}})
def button(b, down): ev({"type": "btn", "data": {"down": down, "button": b}})
def key(names):
    ks = names.split("+")
    for k in ks: ev({"type": "key", "data": {"down": True, "key": {"type": "qcode", "data": k}}}); time.sleep(0.03)
    for k in reversed(ks): ev({"type": "key", "data": {"down": False, "key": {"type": "qcode", "data": k}}}); time.sleep(0.03)
    time.sleep(0.12)
QC = {" ": "spc", "-": "minus", ".": "dot", "/": "slash", "\n": "ret", "|": "shift+backslash", "'": "apostrophe", ":": "shift+semicolon"}
def type_text(t):
    for c in t:
        key(QC.get(c) or (("shift+" + c.lower()) if c.isupper() else c))

# Orbital's keyboard mouse (Super+0 toggles it): digits 4/6/8/2 move by the speed, 5 = left
# button, 1 = right button, 3/9 halve/double the speed. The pointer starts at (0, 0).
KPOS = [0, 0]
def kpress(k, n=1):
    for _ in range(n):
        ev({"type": "key", "data": {"down": True, "key": {"type": "qcode", "data": k}}}); time.sleep(0.02)
        ev({"type": "key", "data": {"down": False, "key": {"type": "qcode", "data": k}}}); time.sleep(0.05)
def kmove(x, y):
    dx, dy = x - KPOS[0], y - KPOS[1]
    for d, neg, pos in ((dx, "4", "6"), (dy, "8", "2")):
        k = pos if d > 0 else neg
        kpress(k, abs(d) // 32)          # speed 32
        r = abs(d) % 32
        if r >= 2:
            kpress("3", 4); kpress(k, r // 2); kpress("9", 4)   # speed 2, then back to 32
    KPOS[0], KPOS[1] = x - (dx % 2 if dx > 0 else 0), y - (dy % 2 if dy > 0 else 0)
    time.sleep(0.3)

def wait_serial(text, timeout=900):
    end = time.time() + timeout
    while time.time() < end:
        if os.path.exists(serial) and text.encode() in open(serial, "rb").read(): return
        if qemu.poll() is not None: raise SystemExit("qemu exited")
        time.sleep(1)
    raise SystemExit(f"timeout waiting for {text!r}")

def shot(name):
    qmp("screendump", filename=os.path.join(out, name + ".png"), format="png")  # QEMU 7.1+
    print("shot", name, flush=True)

def steps():
    yield from sys.argv[2:]
    # Then follow OUTDIR/steps.txt: append lines to drive the running VM; "quit" ends it.
    path, done = os.path.join(out, "steps.txt"), 0
    open(path, "a").close()
    while True:
        lines = open(path).read().splitlines()
        for l in lines[done:]:
            if l.strip() == "quit": return
            if l.strip(): yield l.strip()
        done = len(lines)
        time.sleep(0.5)

try:
    for s in steps():
        k, _, v = s.partition(":")
        if s == "quit": break  # also as an argument, not only in steps.txt
        if k == "wait": wait_serial(v)
        elif k == "sleep": time.sleep(float(v))
        elif k == "shot": shot(v)
        elif k == "move": abs_move(*map(int, v.split(",")))
        elif k in ("click", "rclick"):
            x, y = map(int, v.split(",")); abs_move(x, y); time.sleep(0.3)
            b = "left" if k == "click" else "right"
            button(b, True); time.sleep(0.15); button(b, False)
        elif k == "drag":
            x1, y1, x2, y2 = map(int, v.split(","))
            abs_move(x1, y1); time.sleep(0.3); button("left", True); time.sleep(0.2)
            for i in range(1, 21):
                abs_move(x1 + (x2 - x1) * i // 20, y1 + (y2 - y1) * i // 20); time.sleep(0.04)
            time.sleep(0.3); button("left", False)
        elif k == "ksim": key("meta_l+0")
        elif k in ("kclick", "krclick"):
            kmove(*map(int, v.split(",")))
            b = "5" if k == "kclick" else "1"
            ev({"type": "key", "data": {"down": True, "key": {"type": "qcode", "data": b}}}); time.sleep(0.15)
            ev({"type": "key", "data": {"down": False, "key": {"type": "qcode", "data": b}}})
        elif k == "kmove": kmove(*map(int, v.split(",")))
        elif k == "key": key(v)
        elif k == "type": type_text(v)
        elif k == "serial": serial_type(v)
        elif k == "rec": rec["on"] = v == "on"
        else: print("bad step", s, flush=True); continue
        print("ok", s, flush=True)
finally:
    os.killpg(qemu.pid, 9)
