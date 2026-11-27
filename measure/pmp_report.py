"""Summarise gdb stack samples (out/pmp.raw) by library and code offset."""
import re, sys, collections
maps = []
for line in open(sys.argv[2]):
    p = line.split()
    if len(p) >= 6 and 'x' in p[1]:
        lo, hi = (int(x, 16) for x in p[0].split('-'))
        maps.append((lo, hi, int(p[2], 16), ' '.join(p[5:]).rsplit('/', 1)[-1]))
def where(a):
    for lo, hi, off, name in maps:
        if lo <= a < hi: return name, a - lo + off
    return '?', a
samples = open(sys.argv[1]).read().split('=== ')[1:]
leaf_lib = collections.Counter(); leaf_fn = collections.Counter(); incl = collections.Counter()
for s in samples:
    frames = []
    for m in re.finditer(r'^#(\d+)\s+(?:(0x[0-9a-f]+) in )?(\S+)', s, re.M):
        if m.group(2): lib, off = where(int(m.group(2), 16)); frames.append((lib, off, m.group(3)))
        else: frames.append(('leaf', 0, m.group(3)))
    if not frames: continue
    leaf = frames[0]
    if leaf[0] == 'leaf' and len(frames) > 1: lib = frames[1][0] + ' <- ' + leaf[2]
    else: lib = leaf[0] if leaf[2] == '??' else f"{leaf[0]}:{leaf[2]}"
    leaf_lib[lib] += 1
    seen = set()
    for f in frames[:18]:
        key = f"{f[0]}+{f[1]:#x}" if f[0] != 'leaf' else f[2]
        if key not in seen: seen.add(key); incl[key] += 1
n = len(samples)
print(f"{n} samples\n-- where the main thread was (leaf, with caller lib for libc) --")
for k, v in leaf_lib.most_common(20): print(f"{100*v/n:5.1f}%  {k}")
print("-- frames on the stack most often (inclusive) --")
for k, v in incl.most_common(40): print(f"{100*v/n:5.1f}%  {k}")
