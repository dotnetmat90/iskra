#!/usr/bin/env python3
# qga.py SOCK "shell command" [timeout]: run as root in the guest through qemu-guest-agent; prints output, exits with its status.
import json, socket, sys, time, base64
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw")
def call(cmd, args=None):
    sid = int(time.time()*1000) % 100000
    f.write(json.dumps({"execute": "guest-sync", "arguments": {"id": sid}}) + "\n"); f.flush()
    while json.loads(f.readline()).get("return") != sid: pass
    f.write(json.dumps({"execute": cmd, "arguments": args or {}}) + "\n"); f.flush()
    r = json.loads(f.readline())
    if "error" in r: sys.exit("qga: " + r["error"]["desc"])
    return r["return"]
pid = call("guest-exec", {"path": "/bin/sh", "arg": ["-c", sys.argv[2]], "capture-output": True})["pid"]
# Monotonic: time the host machine slept must not count against the guest.
end = time.monotonic() + float(sys.argv[3] if len(sys.argv) > 3 else 600)
while time.monotonic() < end:
    st = call("guest-exec-status", {"pid": pid})
    if st["exited"]:
        sys.stdout.write(base64.b64decode(st.get("out-data", "")).decode(errors="replace"))
        sys.stderr.write(base64.b64decode(st.get("err-data", "")).decode(errors="replace"))
        sys.exit(st.get("exitcode", 1))
    time.sleep(1)
sys.exit("timeout")
