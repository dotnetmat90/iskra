#!/usr/bin/env python3
"""Write a directory tree as a newc initramfs to stdout, owned by root.

    mkroot.py DIR

Keeps modes and symlinks; every file is owned by uid/gid 0 whoever runs this, and /dev/console
is added, so the tree can be built without root (apk --usermode)."""
import os, stat, sys

ino = 0
def entry(out, name, mode, data=b"", rdev=(0, 0)):
    global ino
    ino += 1
    name_b = name.encode() + b"\0"
    fields = [ino, mode, 0, 0, 1, 0, len(data), 0, 0, rdev[0], rdev[1], len(name_b), 0]
    head = b"070701" + b"".join(b"%08X" % f for f in fields) + name_b
    head += b"\0" * (-len(head) % 4)
    out.write(head)
    out.write(data)
    out.write(b"\0" * (-len(data) % 4))

root = sys.argv[1]
out = sys.stdout.buffer
for d, dirs, files in os.walk(root):
    dirs.sort()
    rel = os.path.relpath(d, root)
    for n in sorted(dirs) + sorted(files):
        p = os.path.join(d, n)
        name = n if rel == "." else f"{rel}/{n}"
        st = os.lstat(p)
        m = st.st_mode
        if stat.S_ISLNK(m):
            entry(out, name, m, os.readlink(p).encode())
        elif stat.S_ISDIR(m):
            entry(out, name, m)
        elif stat.S_ISREG(m):
            with open(p, "rb") as f:
                entry(out, name, m, f.read())
        # device nodes, sockets, fifos: devtmpfs provides /dev at boot
entry(out, "dev/console", 0o020600, rdev=(5, 1))
entry(out, "TRAILER!!!", 0)
