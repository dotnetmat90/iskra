#!/usr/bin/env python3
# tools/vm/type.sh NAME TEXT: type TEXT and Enter on the test VM NAME's keyboard (tools/vm/qemu.sh)
# through QMP, by US key positions: lower and upper case letters, digits, space, - _ . / only.
import json, os, socket, sys, time
SHIFTED = {"_": "minus"}
NAMES = {"-": "minus", " ": "spc", ".": "dot", "/": "slash", "\n": "ret"}
name, text = sys.argv[1], sys.argv[2] + "\n"
keys = []
for c in text:  # all of it is checked before the first key is sent
    if c in SHIFTED or (c.isascii() and c.isupper()):
        keys.append(["shift", SHIFTED.get(c, c.lower())])
    elif c in NAMES or (c.isascii() and (c.islower() or c.isdigit())):
        keys.append([NAMES.get(c, c)])
    else:
        sys.exit(f"type.sh: cannot type {c!r}")
s = socket.socket(socket.AF_UNIX)
s.connect(f"{os.environ.get('VMDIR', '/home/mattryznar/scratch/vm')}/{name}.qmp")
f = s.makefile("rw")
def qmp(command, **arguments):
    f.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
    f.flush()
    while True:  # events come in between
        r = json.loads(f.readline())
        if "return" in r:
            return
        if "error" in r:
            sys.exit(f"type.sh: {r['error']}")
f.readline()
qmp("qmp_capabilities")
for k in keys:
    qmp("send-key", keys=[{"type": "qcode", "data": x} for x in k])
    time.sleep(0.15)
