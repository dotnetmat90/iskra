#!/usr/bin/env python3
"""Copy the firmware that the modules under ROOT ask for, zstd-compressed, to ROOT/lib/firmware.

    pick-firmware.py LINUX_FIRMWARE LIST ROOT KVER

A module names its files with MODULE_FIRMWARE (modinfo -F firmware). Links are in WHENCE
("Link: a -> b"), since the release archive has none. Of iwlwifi's numbered versions
(name-NN.ucode), only the newest one named by the driver or, if none is, the newest there is."""
import fnmatch, os, re, shutil, subprocess, sys
from pathlib import Path

fw, lst, root, kver = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4]
globs = [l.strip() for l in lst.read_text().splitlines() if l.strip() and not l.startswith("#")]
links = {}
for line in (fw / "WHENCE").read_text(errors="replace").splitlines():
    if m := re.match(r"Link:\s+(.+?)\s+->\s+(.+)", line):
        src, dst = (x.replace("\\ ", " ") for x in m.groups())
        links[src] = os.path.normpath(os.path.join(os.path.dirname(src), dst))

def find(name):
    """The real path of firmware `name` in the release, or None."""
    for _ in range(5):
        if (fw / name).is_file():
            return name
        if name not in links:
            return None
        name = links[name]
    return None

wanted = set()
for ko in (root / "lib/modules" / kver).rglob("*.ko"):
    out = subprocess.run(["modinfo", "-F", "firmware", str(ko)], capture_output=True, text=True, check=True).stdout
    wanted.update(out.split())

def allowed(n):
    return any(fnmatch.fnmatch(n, g) for g in globs)

present = {str(p.relative_to(fw)) for p in fw.rglob("*") if p.is_file()} | set(links)
chosen, missing, families = set(), [], {}
for n in sorted(wanted):
    if not allowed(n):
        missing.append(n + " (not in firmware.list)")
        continue
    if m := re.fullmatch(r"(.*iwlwifi-.*-)(\d+)\.ucode", n):
        families.setdefault(m[1], []).append(int(m[2]))
        continue
    hits = [p for p in present if fnmatch.fnmatch(p, n)] if any(c in n for c in "*?[") else [n]
    hits = [h for h in hits if find(h)]
    chosen.update(hits)
    if not hits:
        missing.append(n)
for prefix, named in families.items():
    # The driver tries its newest supported API first, then older ones: newest present, not newer.
    base = prefix.rsplit("/", 1)[-1]
    best = None
    for p in present:
        m = re.fullmatch(r"((?:.*/)?)" + re.escape(base) + r"(\d+)\.ucode", p)
        if m and int(m[2]) <= max(named) and find(p) and (best is None or int(m[2]) > best[0]):
            best = (int(m[2]), p)
    if best:
        chosen.add(f"{prefix}{best[0]}.ucode\0{best[1]}")
        for p in present:
            if os.path.basename(p) == base.rstrip("-") + ".pnvm":
                chosen.add(os.path.join(os.path.dirname(prefix), os.path.basename(p)).lstrip("/") + "\0" + p)
    else:
        missing.append(prefix + "*.ucode")

dest = root / "lib/firmware"
for entry in sorted(chosen):
    name, _, src = entry.partition("\0")
    real = find(src or name)
    out = dest / (name + ".zst")
    out.parent.mkdir(parents=True, exist_ok=True)
    # The kernel's decoder accepts windows up to 8 MiB, and needs the CRC32 check.
    subprocess.run(["zstd", "-q", "-19", "--check", "-f", str(fw / real), "-o", str(out)], check=True)
for p in [fw / "WHENCE", *fw.glob("LICEN[CS]E*"), *(fw / "LICENSES").glob("*")]:
    if p.is_file():
        (dest / "licences").mkdir(parents=True, exist_ok=True)
        shutil.copy(p, dest / "licences" / p.name)
print(f"firmware: {len(chosen)} files; not found or left out: {len(missing)}")
for m in missing:
    print("  -", m)
